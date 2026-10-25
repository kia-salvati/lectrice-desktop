//! Against a tiny local HTTP/1.1 server (no network, no real model).

use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use super::*;

const USER_AGENT_VALUE: &str = "Lectrice/0.0.0-test";
const BODY_BYTES: usize = 200_000;
const OFFSET: u64 = 1234;
const SHORT_TIMEOUT: Duration = Duration::from_millis(300);
const FILE_PATH: &str = "/file";
const REDIRECT_PATH: &str = "/redirect";

#[derive(Clone, Copy)]
enum Behaviour {
    Ranges,
    IgnoreRange,
    Status(u16),
    /// Announces the whole body, sends this many bytes, then closes.
    CutAfter(usize),
    /// Sends the headers and a few bytes, then stops talking.
    Stall,
}

/// One request's headers, names lower-cased.
type Headers = Vec<(String, String)>;

struct Server {
    url: String,
    requests: Arc<Mutex<Vec<Headers>>>,
}

fn body() -> Vec<u8> {
    (0..BODY_BYTES).map(|index| (index % 251) as u8).collect()
}

fn serve(behaviour: Behaviour) -> Server {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let requests = Arc::new(Mutex::new(Vec::new()));
    let seen = requests.clone();
    let location = format!("{base}{FILE_PATH}");
    thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(stream) = stream else { return };
            let seen = seen.clone();
            let location = location.clone();
            thread::spawn(move || answer(stream, behaviour, &seen, &location));
        }
    });
    Server { url: format!("{base}{FILE_PATH}"), requests }
}

fn answer(mut stream: TcpStream, behaviour: Behaviour, seen: &Mutex<Vec<Headers>>, location: &str) {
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
    let body = body();

    if request_line.contains(REDIRECT_PATH) {
        let _ = write!(stream, "HTTP/1.1 302 Found\r\nLocation: {location}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        return;
    }
    match behaviour {
        Behaviour::Ranges if range_start.is_some() => {
            let start = range_start.unwrap();
            let part = &body[start..];
            let head = format!(
                "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes {start}-{}/{}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len() - 1,
                body.len(),
                part.len()
            );
            let _ = stream.write_all(head.as_bytes()).and_then(|()| stream.write_all(part));
        }
        Behaviour::Ranges | Behaviour::IgnoreRange => {
            let head = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
            let _ = stream.write_all(head.as_bytes()).and_then(|()| stream.write_all(&body));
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
            thread::sleep(SHORT_TIMEOUT * 10);
        }
    }
}

fn source() -> HttpModelSource {
    HttpModelSource::new(HttpSettings { user_agent: USER_AGENT_VALUE.into(), connect_timeout: SHORT_TIMEOUT, read_timeout: SHORT_TIMEOUT }).unwrap()
}

fn read_all(opened: Opened) -> Result<Vec<u8>, SourceError> {
    let mut stream = opened.stream;
    let mut bytes = Vec::new();
    while let Some(chunk) = stream.next_chunk()? {
        bytes.extend(chunk);
    }
    Ok(bytes)
}

fn header<'a>(headers: &'a [(String, String)], name: &str) -> Option<&'a str> {
    headers.iter().find(|(header, _)| header == name).map(|(_, value)| value.as_str())
}

#[test]
fn downloads_from_the_start_with_only_a_neutral_user_agent() {
    let server = serve(Behaviour::Ranges);

    let opened = source().open(&server.url, 0).unwrap();

    assert!(!opened.resumed);
    assert_eq!(read_all(opened).unwrap(), body());
    let requests = server.requests.lock().unwrap();
    assert_eq!(header(&requests[0], "user-agent"), Some(USER_AGENT_VALUE));
    assert_eq!(header(&requests[0], "range"), None);
    let names: Vec<&str> = requests[0].iter().map(|(name, _)| name.as_str()).collect();
    assert!(names.iter().all(|name| ["user-agent", "host", "accept"].contains(name)), "unexpected headers {names:?}");
}

#[test]
fn resumes_with_a_range_request() {
    let server = serve(Behaviour::Ranges);

    let opened = source().open(&server.url, OFFSET).unwrap();

    assert!(opened.resumed);
    assert_eq!(read_all(opened).unwrap(), body()[OFFSET as usize..]);
    assert_eq!(header(&server.requests.lock().unwrap()[0], "range"), Some("bytes=1234-"));
}

#[test]
fn a_server_that_ignores_the_range_starts_from_zero() {
    let server = serve(Behaviour::IgnoreRange);

    let opened = source().open(&server.url, OFFSET).unwrap();

    assert!(!opened.resumed);
    assert_eq!(read_all(opened).unwrap(), body());
}

#[test]
fn follows_redirects() {
    let server = serve(Behaviour::Ranges);
    let redirect = server.url.replace(FILE_PATH, REDIRECT_PATH);

    let opened = source().open(&redirect, 0).unwrap();

    assert_eq!(read_all(opened).unwrap(), body());
    assert_eq!(server.requests.lock().unwrap().len(), 2);
}

#[test]
fn error_statuses_are_reported_with_their_code() {
    for code in [404, 503] {
        let server = serve(Behaviour::Status(code));

        let error = source().open(&server.url, 0).err().unwrap();

        assert_eq!(error, SourceError::Status { code });
        assert_eq!(error.is_transient_status(), code == 503);
    }
}

#[test]
fn a_cut_connection_is_a_network_error() {
    let server = serve(Behaviour::CutAfter(BODY_BYTES / 2));

    let error = read_all(source().open(&server.url, 0).unwrap()).unwrap_err();

    assert!(matches!(error, SourceError::Network { .. }), "{error:?}");
}

#[test]
fn a_stalled_read_times_out_as_a_network_error() {
    let server = serve(Behaviour::Stall);

    let error = read_all(source().open(&server.url, 0).unwrap()).unwrap_err();

    assert!(matches!(error, SourceError::Network { .. }), "{error:?}");
}

#[test]
fn nobody_listening_is_a_network_error_without_the_address() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}{FILE_PATH}", listener.local_addr().unwrap());
    drop(listener);

    let SourceError::Network { detail } = source().open(&url, 0).err().unwrap() else { panic!("not a network error") };

    assert!(!detail.contains(FILE_PATH), "{detail}");
}
