use std::future::{Future, IntoFuture};
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use agent_client_protocol::schema::v1::{
    AudioContent, ContentBlock, ImageContent, McpServer, NewSessionRequest, PromptCapabilities,
    PromptRequest, ResourceLink, SessionId, SetSessionConfigOptionRequest, SetSessionModeRequest,
    TextContent,
};
use agent_client_protocol::{Agent, ConnectionTo};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use tokio::sync::oneshot;
use tokio::task;
use tokio::time;
use vmux_api::protocol::{AgentAttachment, AgentPromptComposition, AgentRunStatus, ServiceMessage};
use vmux_path::BoundedRegular;

use super::protocol::{AcpAttachment, AcpConfigStateInput, AcpSelectedConfigInput};
use super::shared::{AcpShared, PromptBegin, PromptFinish};
use crate::{AcpProjectionEvent, AcpSelectionSnapshot};

pub(super) const PROMPT_MEDIA_FILE_LIMIT: u64 = 8 * 1024 * 1024;
const PROMPT_MEDIA_TOTAL_LIMIT: u64 = 64 * 1024 * 1024;

struct MediaBase64Read {
    path: String,
    limit: u64,
}

impl IntoFuture for MediaBase64Read {
    type Output = Option<(String, u64)>;
    type IntoFuture = Pin<Box<dyn Future<Output = Self::Output> + Send>>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            task::spawn_blocking(move || {
                let bytes =
                    Vec::<u8>::try_from(BoundedRegular(self.path.as_ref(), self.limit)).ok()?;
                let size = u64::try_from(bytes.len()).ok()?;
                Some((STANDARD.encode(bytes), size))
            })
            .await
            .ok()
            .flatten()
        })
    }
}

struct PromptBlocks {
    capabilities: PromptCapabilities,
    text: String,
    context: Option<String>,
    attachments: Vec<AgentAttachment>,
}

impl IntoFuture for PromptBlocks {
    type Output = Vec<ContentBlock>;
    type IntoFuture = Pin<Box<dyn Future<Output = Self::Output> + Send>>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            let mut blocks = Vec::with_capacity(self.attachments.len() + 1);
            let mut remaining_media_bytes = PROMPT_MEDIA_TOTAL_LIMIT;
            let text = String::from(AgentPromptComposition(&self.text, self.context.as_deref()));
            if !text.is_empty() {
                blocks.push(ContentBlock::Text(TextContent::new(text)));
            }
            for attachment in &self.attachments {
                let uri = String::from(AcpAttachment(attachment));
                let media_supported = (self.capabilities.image
                    && attachment.mime_type.starts_with("image/"))
                    || (self.capabilities.audio && attachment.mime_type.starts_with("audio/"));
                let limit = PROMPT_MEDIA_FILE_LIMIT.min(remaining_media_bytes);
                let media = if media_supported && attachment.size <= limit && limit > 0 {
                    MediaBase64Read {
                        path: attachment.path.clone(),
                        limit,
                    }
                    .await
                } else {
                    None
                };
                if let Some((data, size)) = media {
                    remaining_media_bytes = remaining_media_bytes.saturating_sub(size);
                    if self.capabilities.image && attachment.mime_type.starts_with("image/") {
                        blocks.push(ContentBlock::Image(
                            ImageContent::new(data, attachment.mime_type.clone()).uri(uri),
                        ));
                        continue;
                    }
                    if self.capabilities.audio && attachment.mime_type.starts_with("audio/") {
                        blocks.push(ContentBlock::Audio(AudioContent::new(
                            data,
                            attachment.mime_type.clone(),
                        )));
                        continue;
                    }
                }
                blocks.push(ContentBlock::ResourceLink(
                    ResourceLink::new(attachment.name.clone(), uri)
                        .mime_type(Some(attachment.mime_type.clone()))
                        .size(i64::try_from(attachment.size).ok()),
                ));
            }
            blocks
        })
    }
}

#[cfg(test)]
pub(super) struct PromptBuilder {
    capabilities: PromptCapabilities,
}

#[cfg(test)]
impl PromptBuilder {
    pub(super) fn new(capabilities: PromptCapabilities) -> Self {
        Self { capabilities }
    }

    pub(super) async fn build_blocks(
        &self,
        text: &str,
        context: Option<&str>,
        attachments: &[AgentAttachment],
    ) -> Vec<ContentBlock> {
        PromptBlocks {
            capabilities: self.capabilities.clone(),
            text: text.to_string(),
            context: context.map(str::to_string),
            attachments: attachments.to_vec(),
        }
        .await
    }
}

pub(super) struct PromptDispatch {
    pub(super) cx: ConnectionTo<Agent>,
    pub(super) shared: Arc<AcpShared>,
    pub(super) session_id: Option<SessionId>,
    pub(super) mcp_servers: Vec<McpServer>,
    pub(super) prompt_capabilities: PromptCapabilities,
    pub(super) text: String,
    pub(super) context: Option<String>,
    pub(super) attachments: Vec<AgentAttachment>,
    pub(super) preferred_mode: Option<String>,
}

#[cfg(test)]
impl PromptDispatch {
    pub(super) async fn ensure_session<F, Fut, E>(
        session_id: &mut Option<SessionId>,
        create: F,
    ) -> Result<(SessionId, bool), E>
    where
        F: FnOnce() -> Fut,
        Fut: Future<Output = Result<SessionId, E>>,
    {
        if let Some(sid) = session_id.clone() {
            return Ok((sid, false));
        }
        let sid = create().await?;
        *session_id = Some(sid.clone());
        Ok((sid, true))
    }
}

impl IntoFuture for PromptDispatch {
    type Output = Result<Option<SessionId>, agent_client_protocol::Error>;
    type IntoFuture = Pin<Box<dyn Future<Output = Self::Output> + Send>>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            let my_gen = u64::from(PromptBegin(&self.shared.prompt, &self.shared.projection));
            let (active_session_id, created) = if let Some(sid) = self.session_id {
                (sid, false)
            } else {
                let mut new_session = NewSessionRequest::new(PathBuf::from(self.shared.as_ref()));
                new_session.mcp_servers = self.mcp_servers;
                match self.cx.send_request(new_session).block_task().await {
                    Ok(response) => {
                        let config_options = response.config_options.as_deref().unwrap_or_default();
                        let _ =
                            self.shared
                                .projection
                                .events
                                .send(AcpProjectionEvent::ConfigState(AcpConfigStateInput {
                                    config_options: config_options.to_vec(),
                                    modes: response.modes.clone(),
                                }));
                        (response.session_id, true)
                    }
                    Err(err) => {
                        if self.shared.prompt.active_gen.load(Ordering::SeqCst) == my_gen {
                            let _ = self
                                .shared
                                .projection
                                .events
                                .send(AcpProjectionEvent::Status(AgentRunStatus::Errored(
                                    format!("acp session/new failed: {err}"),
                                )));
                        }
                        return Ok(None);
                    }
                }
            };
            if created {
                let _ = self
                    .shared
                    .stream_tx
                    .send(ServiceMessage::AcpSessionCreated {
                        sid: self.shared.sid.clone(),
                        acp_session_id: active_session_id.to_string(),
                    });
            }
            let cx_prompt = self.cx.clone();
            let shared = self.shared.clone();
            let capabilities = self.prompt_capabilities;
            let text = self.text;
            let context = self.context;
            let attachments = self.attachments;
            let preferred_mode = self.preferred_mode;
            let spawned_session_id = active_session_id.clone();
            self.cx.spawn(async move {
                PreferredModeDispatch {
                    cx: cx_prompt.clone(),
                    shared: shared.clone(),
                    active_session_id: spawned_session_id.clone(),
                    preferred_mode,
                }
                .await;
                let blocks = PromptBlocks {
                    capabilities,
                    text,
                    context,
                    attachments,
                }
                .await;
                let prompt = PromptRequest::new(spawned_session_id, blocks);
                let errored = match cx_prompt.send_request(prompt).block_task().await {
                    Ok(_) => None,
                    Err(err) => Some(err.to_string()),
                };
                let _ = bool::from(PromptFinish(
                    &shared.prompt,
                    &shared.projection,
                    my_gen,
                    errored,
                ));
                Ok(())
            })?;
            Ok(Some(active_session_id))
        })
    }
}

struct PreferredModeDispatch {
    cx: ConnectionTo<Agent>,
    shared: Arc<AcpShared>,
    active_session_id: SessionId,
    preferred_mode: Option<String>,
}

impl IntoFuture for PreferredModeDispatch {
    type Output = ();
    type IntoFuture = Pin<Box<dyn Future<Output = ()> + Send>>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            let Some(mode_id) = self.preferred_mode else {
                return;
            };
            let (response, receiver) = oneshot::channel::<AcpSelectionSnapshot>();
            let _ = self
                .shared
                .projection
                .events
                .send(AcpProjectionEvent::SelectionSnapshot(response));
            let available_mode = receiver
                .await
                .unwrap_or_default()
                .configs
                .into_iter()
                .find(|config| config.category.as_deref() == Some("mode"));
            let Some(mode) = available_mode else {
                return;
            };
            if mode.current_value == mode_id
                || !mode.values.iter().any(|option| option.value == mode_id)
            {
                return;
            }
            if let Some(config_id) = mode.config_id.as_ref() {
                match time::timeout(
                    Duration::from_secs(15),
                    self.cx
                        .send_request(SetSessionConfigOptionRequest::new(
                            self.active_session_id,
                            config_id.clone(),
                            mode_id.clone(),
                        ))
                        .block_task(),
                )
                .await
                {
                    Ok(Ok(response)) => {
                        let _ =
                            self.shared
                                .projection
                                .events
                                .send(AcpProjectionEvent::SelectedConfig(AcpSelectedConfigInput {
                                    config_id: Some(config_id.clone()),
                                    value: mode_id,
                                    config_options: response.config_options,
                                }));
                    }
                    Ok(Err(error)) => {
                        tracing::warn!(target: "acp", sid = %self.shared.sid, "initial mode selection failed: {error}");
                    }
                    Err(_) => {
                        tracing::warn!(target: "acp", sid = %self.shared.sid, "initial mode selection timed out");
                    }
                }
            } else {
                match time::timeout(
                    Duration::from_secs(15),
                    self.cx
                        .send_request(SetSessionModeRequest::new(
                            self.active_session_id,
                            mode_id.clone(),
                        ))
                        .block_task(),
                )
                .await
                {
                    Ok(Ok(_)) => {
                        let _ =
                            self.shared
                                .projection
                                .events
                                .send(AcpProjectionEvent::SelectedConfig(AcpSelectedConfigInput {
                                    config_id: None,
                                    value: mode_id,
                                    config_options: Vec::new(),
                                }));
                    }
                    Ok(Err(error)) => {
                        tracing::warn!(target: "acp", sid = %self.shared.sid, "initial mode selection failed: {error}");
                    }
                    Err(_) => {
                        tracing::warn!(target: "acp", sid = %self.shared.sid, "initial mode selection timed out");
                    }
                }
            }
        })
    }
}

pub(super) struct SessionConfigDispatch {
    pub(super) cx: ConnectionTo<Agent>,
    pub(super) shared: Arc<AcpShared>,
    pub(super) session_id: Option<SessionId>,
    pub(super) request_id: u64,
    pub(super) config_id: Option<String>,
    pub(super) value: String,
}

impl IntoFuture for SessionConfigDispatch {
    type Output = ();
    type IntoFuture = Pin<Box<dyn Future<Output = ()> + Send>>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            let Some(sid) = self.session_id else {
                let _ = self.shared.events.stream_tx.send(
                    ServiceMessage::AcpSessionConfigSelectionResult {
                        sid: self.shared.events.sid.clone(),
                        request_id: self.request_id,
                        config_id: self.config_id,
                        value: self.value,
                        succeeded: false,
                    },
                );
                return;
            };
            let result = if let Some(config_id) = self.config_id.as_ref() {
                time::timeout(
                    Duration::from_secs(15),
                    self.cx
                        .send_request(SetSessionConfigOptionRequest::new(
                            sid,
                            config_id.clone(),
                            self.value.clone(),
                        ))
                        .block_task(),
                )
                .await
                .map_err(|_| "set_config_option timed out".to_string())
                .and_then(|res| {
                    res.map(|response| response.config_options)
                        .map_err(|err| err.to_string())
                })
            } else {
                time::timeout(
                    Duration::from_secs(15),
                    self.cx
                        .send_request(SetSessionModeRequest::new(sid, self.value.clone()))
                        .block_task(),
                )
                .await
                .map_err(|_| "set_mode timed out".to_string())
                .and_then(|res| res.map(|_| Vec::new()).map_err(|err| err.to_string()))
            };
            let succeeded = match result {
                Ok(config_options) => {
                    let _ = self
                        .shared
                        .projection
                        .events
                        .send(AcpProjectionEvent::SelectedConfig(AcpSelectedConfigInput {
                            config_id: self.config_id.clone(),
                            value: self.value.clone(),
                            config_options,
                        }));
                    true
                }
                Err(err) => {
                    tracing::warn!(target: "acp", sid = %self.shared.sid, "session config selection failed: {err}");
                    false
                }
            };
            let _ = self.shared.events.stream_tx.send(
                ServiceMessage::AcpSessionConfigSelectionResult {
                    sid: self.shared.events.sid.clone(),
                    request_id: self.request_id,
                    config_id: self.config_id,
                    value: self.value,
                    succeeded,
                },
            );
        })
    }
}

#[cfg(all(test, unix))]
mod tests {
    use std::ffi::CString;
    use std::fs;
    use std::os::unix::fs::symlink;

    use tokio::runtime::Builder;

    use super::*;

    #[test]
    fn read_media_base64_rejects_fifo_and_symlink_without_blocking() {
        let runtime = Builder::new_current_thread().enable_all().build().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("img.png");
        fs::write(&target, b"png").unwrap();
        let link = dir.path().join("link.png");
        symlink(&target, &link).unwrap();
        let fifo = dir.path().join("pipe.png");
        let name = CString::new(fifo.as_os_str().as_encoded_bytes()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);

        assert!(
            runtime
                .block_on(
                    MediaBase64Read {
                        path: link.to_string_lossy().into_owned(),
                        limit: 1024,
                    }
                    .into_future()
                )
                .is_none()
        );
        assert!(
            runtime
                .block_on(
                    MediaBase64Read {
                        path: fifo.to_string_lossy().into_owned(),
                        limit: 1024,
                    }
                    .into_future()
                )
                .is_none()
        );
    }
}
