use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::Arc;
use std::thread;

use http::header::ETAG;
use http::{Method, StatusCode};
use url::Url;

use super::{
    BoundedResponse, Client, ClientConfig, ClientRequest, ClientResponse, HttpClientError,
    RedirectPolicy,
};

fn serve_responses(responses: Vec<&'static [u8]>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    thread::spawn(move || {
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
    let client = Client::try_from(ClientConfig::default()).unwrap();
    let response = ClientResponse::try_from((
        &client,
        ClientRequest::from(Url::parse(&format!("{base}/ping")).unwrap()),
    ))
    .unwrap();
    assert_eq!(response.status, StatusCode::OK);
    assert_eq!(response.headers.get(ETAG).unwrap(), "\"v1\"");
    let body = Vec::<u8>::try_from(BoundedResponse(response, 64, "test")).unwrap();
    assert_eq!(body, b"hello world");
}

#[test]
fn redirects_respect_policy_and_bounded_read_rejects_overflow() {
    let base = serve_responses(vec![
        b"HTTP/1.1 302 Found\r\nLocation: /final\r\nContent-Length: 0\r\n\r\n",
        b"HTTP/1.1 200 OK\r\nContent-Length: 10\r\n\r\n0123456789",
    ]);
    let client = Client::try_from(ClientConfig {
        redirect: RedirectPolicy::Custom(Arc::new(|history, next| {
            assert_eq!(history.len(), 1);
            assert_eq!(next.path(), "/final");
            Ok(true)
        })),
        ..Default::default()
    })
    .unwrap();
    let response = ClientResponse::try_from((
        &client,
        ClientRequest::from(Url::parse(&format!("{base}/start")).unwrap()),
    ))
    .unwrap();
    assert_eq!(response.status, StatusCode::OK);
    let err = Vec::<u8>::try_from(BoundedResponse(response, 5, "payload")).unwrap_err();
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
    let no_redir = Client::try_from(ClientConfig {
        redirect: RedirectPolicy::None,
        ..Default::default()
    })
    .unwrap();
    let resp = ClientResponse::try_from((
        &no_redir,
        ClientRequest::from((
            Method::GET,
            Url::parse(&format!("{no_redir_base}/start")).unwrap(),
        )),
    ))
    .unwrap();
    assert_eq!(resp.status, StatusCode::FOUND);
}
