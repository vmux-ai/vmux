use serde_json::{Value, json};
use std::env;
use std::fs::OpenOptions;
use std::io::{self, BufReader, Write};
use vmux_contract::event::DiagSeverity;
use vmux_lsp::framing::Frame;

struct MockLsp {
    probe_uri: String,
    recording: bool,
    severity: DiagSeverity,
}

struct MockDiagnostic(Value);

impl From<(DiagSeverity, &str, String)> for MockDiagnostic {
    fn from((severity, uri, message): (DiagSeverity, &str, String)) -> Self {
        let severity = match severity {
            DiagSeverity::Error => 1,
            DiagSeverity::Warning => 2,
            DiagSeverity::Info => 3,
            DiagSeverity::Hint => 4,
        };
        Self(json!({
            "jsonrpc": "2.0",
            "method": "textDocument/publishDiagnostics",
            "params": {
                "uri": uri,
                "diagnostics": [{
                    "range": {"start": {"line": 0, "character": 0},
                              "end": {"line": 0, "character": 3}},
                    "severity": severity,
                    "message": message,
                    "source": "mock"
                }]
            }
        }))
    }
}

struct MockLspStep(bool);

impl From<(&mut MockLsp, Value, &mut io::Stdout)> for MockLspStep {
    fn from((server, msg, stdout): (&mut MockLsp, Value, &mut io::Stdout)) -> Self {
        let method = msg.get("method").and_then(Value::as_str).unwrap_or("");
        let id = msg.get("id").cloned();
        match method {
            "initialize" => {
                let mut capabilities = json!({"foldingRangeProvider": true});
                if server.recording {
                    capabilities["documentSymbolProvider"] = json!(true);
                    capabilities["semanticTokensProvider"] = json!({
                        "legend": {"tokenTypes": ["type"], "tokenModifiers": []},
                        "full": true
                    });
                }
                let resp = json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "result": {"capabilities": capabilities}
                });
                let _ = Frame::new(resp).write(stdout);
            }
            "textDocument/foldingRange" => {
                let resp = json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "result": if server.recording { json!([]) } else { json!([{"startLine": 0, "endLine": 2}]) }
                });
                let _ = Frame::new(resp).write(stdout);
            }
            "textDocument/documentSymbol" => {
                let _ = Frame::new(json!({"jsonrpc":"2.0", "id":id, "result":[]})).write(stdout);
            }
            "textDocument/semanticTokens/full" => {
                let _ = Frame::new(json!({"jsonrpc":"2.0", "id":id, "result":{"data":[]}}))
                    .write(stdout);
            }
            "textDocument/didOpen" if !server.recording => {
                let uri = msg
                    .pointer("/params/textDocument/uri")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let _ = Frame::new(
                    MockDiagnostic::from((server.severity, uri.as_str(), "mock diagnostic".into()))
                        .0,
                )
                .write(stdout);
                if uri.contains("probe-requests") {
                    server.probe_uri = uri;
                    let _ = Frame::new(json!({
                        "jsonrpc": "2.0",
                        "id": 1000,
                        "method": "window/showDocument",
                        "params": {"uri": server.probe_uri},
                    }))
                    .write(stdout);
                }
            }
            "shutdown" => {
                let resp = json!({"jsonrpc": "2.0", "id": id, "result": null});
                let _ = Frame::new(resp).write(stdout);
            }
            "exit" => return Self(false),
            "" if id.is_some() => {
                let code = msg
                    .pointer("/error/code")
                    .and_then(Value::as_i64)
                    .map(|c| c.to_string())
                    .unwrap_or_else(|| "ok".to_string());
                let _ = Frame::new(
                    MockDiagnostic::from((
                        server.severity,
                        server.probe_uri.as_str(),
                        format!("answered {code}"),
                    ))
                    .0,
                )
                .write(stdout);
            }
            _ => {}
        }
        Self(true)
    }
}

fn main() {
    let stdin = io::stdin();
    let mut reader = BufReader::new(stdin.lock());
    let mut stdout = io::stdout();
    let recording = env::args().any(|arg| arg == "--record");
    let mut record = if recording {
        Some(
            OpenOptions::new()
                .create(true)
                .append(true)
                .open("lsp-wire.jsonl")
                .expect("open LSP wire recording"),
        )
    } else {
        None
    };
    let mut server = MockLsp {
        probe_uri: String::new(),
        recording,
        severity: DiagSeverity::Error,
    };
    while let Ok(Some(frame)) = Frame::read(&mut reader) {
        let msg = Value::from(frame);
        if let Some(record) = &mut record {
            let mut line = serde_json::to_vec(&msg).expect("encode LSP recording line");
            line.push(b'\n');
            record.write_all(&line).expect("record LSP message");
        }
        if !MockLspStep::from((&mut server, msg, &mut stdout)).0 {
            break;
        }
        let _ = stdout.flush();
    }
}
