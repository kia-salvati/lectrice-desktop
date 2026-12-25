//! Against a tiny local HTTP/1.1 server (no network, no real model).

use std::net::TcpListener;
use std::time::Duration;

use super::*;
use crate::models::test_server::{Behaviour, FILE_PATH, serve};

const USER_AGENT_VALUE: &str = "Lectrice/0.0.0-test";
const BODY_BYTES: usize = 200_000;
const OFFSET: u64 = 1234;
const SHORT_TIMEOUT: Duration = Duration::from_millis(300);

fn body() -> Vec<u8> {
    (0..BODY_BYTES).map(|index| (index % 251) as u8).collect()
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
    let server = serve(Behaviour::Ranges, body());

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
    let server = serve(Behaviour::Ranges, body());

    let opened = source().open(&server.url, OFFSET).unwrap();

    assert!(opened.resumed);
    assert_eq!(read_all(opened).unwrap(), body()[OFFSET as usize..]);
    assert_eq!(header(&server.requests.lock().unwrap()[0], "range"), Some("bytes=1234-"));
}

#[test]
fn a_server_that_ignores_the_range_starts_from_zero() {
    let server = serve(Behaviour::IgnoreRange, body());

    let opened = source().open(&server.url, OFFSET).unwrap();

    assert!(!opened.resumed);
    assert_eq!(read_all(opened).unwrap(), body());
}

#[test]
fn follows_redirects() {
    let server = serve(Behaviour::Ranges, body());

    let opened = source().open(&server.redirect_url, 0).unwrap();

    assert_eq!(read_all(opened).unwrap(), body());
    assert_eq!(server.requests.lock().unwrap().len(), 2);
}

#[test]
fn error_statuses_are_reported_with_their_code() {
    for code in [404, 503] {
        let server = serve(Behaviour::Status(code), body());

        let error = source().open(&server.url, 0).err().unwrap();

        assert_eq!(error, SourceError::Status { code });
        assert_eq!(error.is_transient_status(), code == 503);
    }
}

#[test]
fn a_cut_connection_is_a_network_error() {
    let server = serve(Behaviour::CutAfter(BODY_BYTES / 2), body());

    let error = read_all(source().open(&server.url, 0).unwrap()).unwrap_err();

    assert!(matches!(error, SourceError::Network { fault: NetworkFault::Cut, .. }), "{error:?}");
}

#[test]
fn a_stalled_read_times_out_as_a_stall() {
    let server = serve(Behaviour::Stall, body());

    let error = read_all(source().open(&server.url, 0).unwrap()).unwrap_err();

    assert!(matches!(error, SourceError::Network { fault: NetworkFault::Stalled, .. }), "{error:?}");
}

#[test]
fn a_server_that_never_answers_is_a_stall() {
    let server = serve(Behaviour::Silent, body());

    let error = source().open(&server.url, 0).err().unwrap();

    assert!(matches!(error, SourceError::Network { fault: NetworkFault::Stalled, .. }), "{error:?}");
}

#[test]
fn the_answer_is_kept_for_the_log() {
    let server = serve(Behaviour::Ranges, body());

    let answer = source().open(&server.url, OFFSET).unwrap().answer;

    assert_eq!(
        answer,
        Answer { status: 206, content_length: Some(BODY_BYTES as u64 - OFFSET), file_bytes: Some(BODY_BYTES as u64), protocol: "HTTP/1.1".into() }
    );
}

#[test]
fn a_file_from_the_start_has_the_size_of_the_answer() {
    let server = serve(Behaviour::IgnoreRange, body());

    let answer = source().open(&server.url, OFFSET).unwrap().answer;

    assert_eq!((answer.status, answer.file_bytes), (200, Some(BODY_BYTES as u64)));
}

#[test]
fn nobody_listening_is_unreachable_with_the_os_code_and_without_the_address() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}{FILE_PATH}", listener.local_addr().unwrap());
    drop(listener);

    let SourceError::Network { fault, os_error, detail } = source().open(&url, 0).err().unwrap() else { panic!("not a network error") };

    assert_eq!(fault, NetworkFault::Unreachable);
    assert!(os_error.is_some(), "{detail}");
    assert!(!detail.contains(FILE_PATH), "{detail}");
}
