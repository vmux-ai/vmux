use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::Arc;

use http::{Method, StatusCode};
use url::Url;

use super::{HttpClient, HttpClientConfig, HttpClientError, HttpClientRequest, RedirectPolicy};

fn serve_responses(responses: Vec<&'static [u8]>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        for response in responses {
            if let Ok((mut stream, _)) = listener.accept() {
                let mut req = [0u8; 4096];
                let _ = stream.read(&mut req);
                let _ = stream.write_all(response);
                let _ = stream.flush();
            }
        }
    });
    format!("http://{addr}")
}

#[test]
fn get_and_chunked_transfer_round_trip() {
    let base = serve_responses(vec![
        b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nETag: \"v1\"\r\n\r\n5\r\nhello\r\n6\r\n world\r\n0\r\n\r\n",
    ]);
    let client = HttpClient::new(HttpClientConfig::default()).unwrap();
    let response = client
        .send(HttpClientRequest::get(
            Url::parse(&format!("{base}/ping")).unwrap(),
        ))
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        response.headers().get(http::header::ETAG).unwrap(),
        "\"v1\""
    );
    let body = response.read_bounded(64, "test").unwrap();
    assert_eq!(body, b"hello world");
}

#[test]
fn redirects_respect_policy_and_bounded_read_rejects_overflow() {
    let base = serve_responses(vec![
        b"HTTP/1.1 302 Found\r\nLocation: /final\r\nContent-Length: 0\r\n\r\n",
        b"HTTP/1.1 200 OK\r\nContent-Length: 10\r\n\r\n0123456789",
    ]);
    let client = HttpClient::new(HttpClientConfig {
        redirect: RedirectPolicy::Custom(Arc::new(|history, next| {
            assert_eq!(history.len(), 1);
            assert_eq!(next.path(), "/final");
            Ok(true)
        })),
        ..Default::default()
    })
    .unwrap();
    let response = client
        .send(HttpClientRequest::get(
            Url::parse(&format!("{base}/start")).unwrap(),
        ))
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let err = response.read_bounded(5, "payload").unwrap_err();
    assert_eq!(
        err,
        HttpClientError::BodyTooLarge {
            subject: "payload".into(),
            max_bytes: 5,
        }
    );

    let no_redir_base = serve_responses(vec![
        b"HTTP/1.1 302 Found\r\nLocation: /other\r\nContent-Length: 0\r\n\r\n",
    ]);
    let no_redir = HttpClient::new(HttpClientConfig {
        redirect: RedirectPolicy::None,
        ..Default::default()
    })
    .unwrap();
    let resp = no_redir
        .send(HttpClientRequest::new(
            Method::GET,
            Url::parse(&format!("{no_redir_base}/start")).unwrap(),
        ))
        .unwrap();
    assert_eq!(resp.status(), StatusCode::FOUND);
}
