use std::fs;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use vmux_lsp::client::ServerClient;
use vmux_lsp::registry::ServerSpec;
use vmux_lsp::server_request::ServerInputSender;
use vmux_lsp::{DiagnosticsChannel, DiagnosticsInbox, WireNotificationSent};

struct Mock {
    _client: ServerClient,
    diagnostics: DiagnosticsInbox,
}

impl Mock {
    fn open(name: &str, dir: &Path) -> Self {
        let file = dir.join(name);
        fs::write(&file, "fn x() {}\n").unwrap();

        let spec = ServerSpec {
            command: env!("CARGO_BIN_EXE_vmux_mock_lsp").to_string(),
            language_id: "rust".into(),
            root_markers: vec![".git".into()],
            ..Default::default()
        };

        let DiagnosticsChannel {
            sender: diagnostics,
            inbox,
        } = DiagnosticsChannel::default();
        let client =
            ServerClient::try_from((&spec, dir, diagnostics, ServerInputSender::default()))
                .expect("mock server spawns and initializes");

        let uri = url::Url::from_file_path(&file).unwrap().to_string();
        let _ = WireNotificationSent::from((&client, uri.as_str(), "rust", 1, "fn x() {}\n"));

        Self {
            _client: client,
            diagnostics: inbox,
        }
    }

    fn await_message(&self, wanted: &str) -> (PathBuf, String) {
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut seen = Vec::new();
        loop {
            for batch in self.diagnostics.0.drain() {
                for diagnostic in batch.diagnostics {
                    if diagnostic.message.contains(wanted) {
                        return (batch.path, diagnostic.message);
                    }
                    seen.push(diagnostic.message);
                }
            }
            assert!(
                Instant::now() < deadline,
                "no {wanted:?} within timeout; saw {seen:?}"
            );
            thread::sleep(Duration::from_millis(20));
        }
    }
}

#[test]
fn mock_server_handshake_and_diagnostics() {
    let tmp = vmux_test::TempDir::new("vmux-ed-tests-lsp-integration").unwrap();
    let mock = Mock::open("main.rs", tmp.path());
    let (path, _) = mock.await_message("mock diagnostic");
    assert_eq!(path, tmp.path().join("main.rs"));
}

#[test]
fn unimplemented_server_request_is_refused_over_real_pipes() {
    let tmp = vmux_test::TempDir::new("vmux-ed-tests-lsp-integration").unwrap();
    let mock = Mock::open("probe-requests.rs", tmp.path());
    assert_eq!(mock.await_message("answered").1, "answered -32601");
}
