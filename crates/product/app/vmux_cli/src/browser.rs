use std::path::Path;

use vmux_api::browser::Url;
use vmux_ecs::cli::CliInvocation;

use crate::driver::CliIo;

pub(crate) struct Open {
    url: Url,
    source: Option<String>,
    anchor: Option<vmux_api::ProcessId>,
}

impl TryFrom<&CliInvocation> for Open {
    type Error = String;

    fn try_from(invocation: &CliInvocation) -> Result<Self, Self::Error> {
        let url = vmux_ecs::cli::CliInvocationOps(invocation)
            .value("url")
            .ok_or("browser URL is missing")?;
        let source = vmux_ecs::cli::CliInvocationOps(invocation)
            .value("source")
            .map(str::to_string);
        let anchor = vmux_ecs::cli::CliInvocationOps(invocation)
            .value("anchor")
            .map(str::parse)
            .transpose()
            .map_err(|error| format!("invalid browser launch anchor: {error}"))?;
        if anchor.is_some() && source.is_none() {
            return Err("browser launch anchor requires a source conversation".into());
        }
        Ok(Self {
            url: Url::parse(url)?,
            source,
            anchor,
        })
    }
}

impl Open {
    pub(crate) fn send(&self, socket: &Path) -> Result<u8, String> {
        CliIo::send_browser_open(socket, &self.url, self.source.clone(), self.anchor)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::net::UnixListener;
    use vmux_api::browser::AgentOpenBrowser;
    use vmux_api::protocol::{AgentCommandResult, AgentRequestId, ClientMessage, ServiceMessage};
    use vmux_transport::service::ServiceCodec;

    #[test]
    fn opening_preserves_the_auth_url_and_waits_for_the_matching_reply() {
        let fixture = tempfile::tempdir().unwrap();
        let socket = fixture.path().join("browser.sock");
        let listener = UnixListener::bind(&socket).unwrap();
        let anchor = vmux_api::ProcessId::new();
        let receiver = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            stream.set_nonblocking(true).unwrap();
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            runtime.block_on(async move {
                let mut stream = tokio::net::UnixStream::from_std(stream).unwrap();
                let message =
                    ServiceCodec::read_client(&mut tokio::io::BufReader::new(&mut stream))
                        .await
                        .unwrap()
                        .unwrap();
                let ClientMessage::AgentRequest {
                    request_id,
                    request,
                    anchor: received_anchor,
                    ..
                } = message
                else {
                    panic!("browser opening must use the existing request bridge");
                };
                assert_eq!(received_anchor, Some(anchor));
                let request = request.decode::<AgentOpenBrowser>().unwrap().unwrap();
                ServiceCodec::write_service(
                    &mut stream,
                    &ServiceMessage::AgentCommandResult {
                        request_id: AgentRequestId::new(),
                        result: AgentCommandResult::Error("unrelated reply".into()),
                    },
                )
                .await
                .unwrap();
                ServiceCodec::write_service(
                    &mut stream,
                    &ServiceMessage::AgentCommandResult {
                        request_id,
                        result: AgentCommandResult::Ok,
                    },
                )
                .await
                .unwrap();
                request
            })
        });
        let url = "https://example.test/auth?state=%2B%2F&challenge=a+b";
        let invocation = CliInvocation {
            command: "browser.open".into(),
            arguments: std::collections::BTreeMap::from([
                ("url".into(), vec![url.into()]),
                ("source".into(), vec!["setup-session".into()]),
                ("anchor".into(), vec![anchor.to_string().into()]),
            ]),
        };
        assert_eq!(Open::try_from(&invocation).unwrap().send(&socket), Ok(0));
        let received = receiver.join().unwrap();
        assert_eq!(received.url, url);
        assert_eq!(received.source.as_deref(), Some("setup-session"));
    }

    #[test]
    fn opening_reports_a_service_error_without_waiting_for_disconnect() {
        let fixture = tempfile::tempdir().unwrap();
        let socket = fixture.path().join("browser.sock");
        let listener = UnixListener::bind(&socket).unwrap();
        let receiver = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            stream.set_nonblocking(true).unwrap();
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            runtime.block_on(async move {
                let mut stream = tokio::net::UnixStream::from_std(stream).unwrap();
                let _ = ServiceCodec::read_client(&mut tokio::io::BufReader::new(&mut stream))
                    .await
                    .unwrap();
                ServiceCodec::write_service(
                    &mut stream,
                    &ServiceMessage::Error {
                        message: "no desktop subscribed to agent commands".into(),
                    },
                )
                .await
                .unwrap();
                let _ = ServiceCodec::read_raw(&mut stream).await;
            });
        });
        let invocation = CliInvocation {
            command: "browser.open".into(),
            arguments: std::collections::BTreeMap::from([(
                "url".into(),
                vec!["https://example.test/auth".into()],
            )]),
        };
        assert_eq!(
            Open::try_from(&invocation).unwrap().send(&socket),
            Err("no desktop subscribed to agent commands".into())
        );
        receiver.join().unwrap();
    }
}
