//! A tiny local HTTP/1.1 server for the download tests (no network, no real model).

use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

pub const FILE_PATH: &str = "/file";
const REDIRECT_PATH: &str = "/redirect";
const STALL: Duration = Duration::from_secs(3);
/// Longer than any test waits.
const FOR_EVER: Duration = Duration::from_secs(60);

#[derive(Clone, Copy)]
pub enum Behaviour {
    Ranges,
    IgnoreRange,
    Status(u16),
    /// Announces the whole body, sends this many bytes, then closes; a resumed request gets the rest.
    CutAfter(usize),
    /// The server's file is complete at this many bytes, which it doesn't announce; a resumed request gets 416.
    TooShort(usize),
    /// Another file is at the address: its size is announced, and ranges of it are served.
    OtherFile(usize),
    /// The same, from a server that ignores the range and sends its short file again.
    AlwaysTooShort(usize),
    /// Sends the headers and a few bytes, then stops talking.
    Stall,
    /// Takes the request and never answers.
    Silent,
    /// Sends every byte without announcing how many, then keeps the connection open.
    HoldOpen,
    /// The first `requests` answers stop this many bytes before the end and keep the connection open.
    HangBefore {
        missing: usize,
        requests: usize,
    },
}

/// One request's headers, names lower-cased.
pub type Headers = Vec<(String, String)>;

pub struct Server {
    /// The file itself.
    pub url: String,
    /// Answers 302 to `url`, like a GitHub release asset.
    pub redirect_url: String,
    pub requests: Arc<Mutex<Vec<Headers>>>,
}

pub fn serve(behaviour: Behaviour, body: Vec<u8>) -> Server {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let requests = Arc::new(Mutex::new(Vec::new()));
    let seen = requests.clone();
    let location = format!("{base}{FILE_PATH}");
    let body = Arc::new(body);
    let answered = Arc::new(AtomicUsize::new(0));
    thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(stream) = stream else { return };
            let seen = seen.clone();
            let (location, body, answered) = (location.clone(), body.clone(), answered.clone());
            thread::spawn(move || answer(stream, behaviour, &body, &seen, &location, &answered));
        }
    });
    Server { url: format!("{base}{FILE_PATH}"), redirect_url: format!("{base}{REDIRECT_PATH}"), requests }
}

fn answer(mut stream: TcpStream, behaviour: Behaviour, body: &[u8], seen: &Mutex<Vec<Headers>>, location: &str, answered: &AtomicUsize) {
    let mut reader = BufReader::new(stream.try_clone().unwrap());
    let mut request_line = String::new();
    reader.read_line(&mut request_line).unwrap();
    let mut headers = Vec::new();
    loop {
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        let line = line.trim_end();
        if line.is_empty() {
            break;
        }
        let (name, value) = line.split_once(':').unwrap();
        headers.push((name.trim().to_ascii_lowercase(), value.trim().to_string()));
    }
    let range_start =
        headers.iter().find(|(name, _)| name == "range").and_then(|(_, value)| value.strip_prefix("bytes=")?.strip_suffix('-')?.parse::<usize>().ok());
    seen.lock().unwrap().push(headers);

    if request_line.contains(REDIRECT_PATH) {
        let _ = write!(stream, "HTTP/1.1 302 Found\r\nLocation: {location}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        return;
    }
    match behaviour {
        Behaviour::Silent => thread::sleep(FOR_EVER),
        Behaviour::HoldOpen => {
            let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n").and_then(|()| stream.write_all(body));
            thread::sleep(FOR_EVER);
        }
        Behaviour::HangBefore { missing, requests } => {
            let start = range_start.unwrap_or(0);
            let status = if range_start.is_some() { "206 Partial Content" } else { "200 OK" };
            let hangs = answered.fetch_add(1, Ordering::SeqCst) < requests;
            let end = if hangs { body.len() - missing } else { body.len() };
            let head = format!("HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len() - start);
            let _ = stream.write_all(head.as_bytes()).and_then(|()| stream.write_all(&body[start..end]));
            if hangs {
                thread::sleep(FOR_EVER);
            }
        }
        Behaviour::Ranges | Behaviour::CutAfter(_) | Behaviour::TooShort(_) if range_start.is_some() => {
            let start = range_start.unwrap();
            if let Behaviour::TooShort(_) = behaviour {
                let _ = write!(stream, "HTTP/1.1 416 Range Not Satisfiable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                return;
            }
            let part = &body[start..];
            let head = format!(
                "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes {start}-{}/{}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len() - 1,
                body.len(),
                part.len()
            );
            let _ = stream.write_all(head.as_bytes()).and_then(|()| stream.write_all(part));
        }
        Behaviour::OtherFile(bytes) => {
            let start = range_start.unwrap_or(0);
            let status = if range_start.is_some() { "206 Partial Content" } else { "200 OK" };
            let head = format!(
                "HTTP/1.1 {status}\r\nContent-Range: bytes {start}-{}/{bytes}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                bytes - 1,
                bytes - start
            );
            let _ = stream.write_all(head.as_bytes()).and_then(|()| stream.write_all(&vec![b'x'; bytes - start]));
        }
        Behaviour::Ranges | Behaviour::IgnoreRange => {
            let head = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
            let _ = stream.write_all(head.as_bytes()).and_then(|()| stream.write_all(body));
        }
        Behaviour::TooShort(bytes) | Behaviour::AlwaysTooShort(bytes) => {
            let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n").and_then(|()| stream.write_all(&body[..bytes]));
        }
        Behaviour::Status(code) => {
            let _ = write!(stream, "HTTP/1.1 {code} Nope\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        }
        Behaviour::CutAfter(sent) => {
            let head = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
            let _ = stream.write_all(head.as_bytes()).and_then(|()| stream.write_all(&body[..sent]));
        }
        Behaviour::Stall => {
            let head = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
            let _ = stream.write_all(head.as_bytes()).and_then(|()| stream.write_all(&body[..10]));
            thread::sleep(STALL);
        }
    }
}
