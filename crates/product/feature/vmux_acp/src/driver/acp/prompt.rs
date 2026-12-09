use std::io::Read;
#[cfg(unix)]
use std::os::unix::fs::OpenOptionsExt;
use std::sync::Arc;
use std::sync::atomic::Ordering;

use agent_client_protocol::schema::v1::{
    AudioContent, ContentBlock, ImageContent, McpServer, NewSessionRequest, PromptCapabilities,
    PromptRequest, ResourceLink, SessionId, SetSessionConfigOptionRequest, SetSessionModeRequest,
    TextContent,
};
use agent_client_protocol::{Agent, ConnectionTo};
use base64::Engine;
use vmux_api::protocol::{AgentAttachment, AgentPromptEnvelope, AgentRunStatus, ServiceMessage};

use super::AcpDriver;
use super::protocol::{
    AcpAttachment, AcpConfigStateInput, AcpSelectedConfigInput, PromptCompletion,
};
use super::shared::AcpShared;

impl AcpShared {
    pub(super) fn begin_prompt(&self) -> u64 {
        let generation = self.active_prompt_gen.fetch_add(1, Ordering::SeqCst) + 1;
        self.cancel_requested.store(false, Ordering::SeqCst);
        self.projection.status(AgentRunStatus::Streaming);
        generation
    }

    pub(super) fn finish_prompt(&self, generation: u64, error: Option<String>) -> bool {
        if self.active_prompt_gen.load(Ordering::SeqCst) != generation {
            return false;
        }
        let cancelled = self.cancel_requested.swap(false, Ordering::SeqCst);
        self.projection.request_snapshot();
        self.projection
            .status(PromptCompletion { cancelled, error }.status());
        true
    }
}
impl AcpDriver {
    async fn encoded_media(path: String, limit: u64) -> Option<(String, u64)> {
        tokio::task::spawn_blocking(move || {
            #[cfg(not(unix))]
            {
                let pre_meta = std::fs::symlink_metadata(&path).ok()?;
                if !pre_meta.file_type().is_file() || pre_meta.len() > limit {
                    return None;
                }
            }
            let mut options = std::fs::OpenOptions::new();
            options.read(true);
            #[cfg(unix)]
            options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
            let file = options.open(&path).ok()?;
            let meta = file.metadata().ok()?;
            if !meta.file_type().is_file() || meta.len() > limit {
                return None;
            }
            let mut bytes = Vec::new();
            file.take(limit.saturating_add(1))
                .read_to_end(&mut bytes)
                .ok()?;
            let size = u64::try_from(bytes.len()).ok()?;
            (size <= limit).then(|| {
                (
                    base64::engine::general_purpose::STANDARD.encode(bytes),
                    size,
                )
            })
        })
        .await
        .ok()
        .flatten()
    }

    pub(super) async fn prompt_content_blocks(
        &self,
        text: &str,
        context: Option<&str>,
        attachments: &[AgentAttachment],
        capabilities: &PromptCapabilities,
    ) -> Vec<ContentBlock> {
        let mut blocks = Vec::with_capacity(attachments.len() + 1);
        let mut remaining_media_bytes = AcpDriver::PROMPT_MEDIA_TOTAL_LIMIT;
        let text = AgentPromptEnvelope::compose(text, context);
        if !text.is_empty() {
            blocks.push(ContentBlock::Text(TextContent::new(text)));
        }
        for attachment in attachments {
            let uri = AcpAttachment(attachment).uri();
            let media_supported = (capabilities.image
                && attachment.mime_type.starts_with("image/"))
                || (capabilities.audio && attachment.mime_type.starts_with("audio/"));
            let limit = AcpDriver::PROMPT_MEDIA_FILE_LIMIT.min(remaining_media_bytes);
            let encoded = if media_supported && attachment.size <= limit && limit > 0 {
                Self::encoded_media(attachment.path.clone(), limit).await
            } else {
                None
            };
            if let Some((data, size)) = encoded {
                remaining_media_bytes = remaining_media_bytes.saturating_sub(size);
                if capabilities.image && attachment.mime_type.starts_with("image/") {
                    blocks.push(ContentBlock::Image(
                        ImageContent::new(data, attachment.mime_type.clone()).uri(uri),
                    ));
                    continue;
                }
                if capabilities.audio && attachment.mime_type.starts_with("audio/") {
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
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) async fn handle_user_input(
        cx: &ConnectionTo<Agent>,
        session_id: &mut Option<SessionId>,
        mcp_servers: &[McpServer],
        prompt_capabilities: &PromptCapabilities,
        shared: &Arc<AcpShared>,
        text: String,
        context: Option<String>,
        attachments: Vec<AgentAttachment>,
        preferred_mode: Option<String>,
    ) -> Result<(), agent_client_protocol::Error> {
        let my_gen = shared.begin_prompt();
        let ensured = AcpDriver
            .ensure_session(session_id, || {
                let mut new_session = NewSessionRequest::new(shared.cwd());
                new_session.mcp_servers = mcp_servers.to_vec();
                let shared = shared.clone();
                let cx = cx.clone();
                async move {
                    cx.send_request(new_session)
                        .block_task()
                        .await
                        .map(|response| {
                            let config_options =
                                response.config_options.as_deref().unwrap_or_default();
                            shared.projection.config_state(AcpConfigStateInput {
                                config_options: config_options.to_vec(),
                                modes: response.modes.clone(),
                            });
                            response.session_id
                        })
                }
            })
            .await;
        let (active_session_id, created) = match ensured {
            Ok(value) => value,
            Err(err) => {
                if shared.active_prompt_gen.load(Ordering::SeqCst) == my_gen {
                    shared.projection.status(AgentRunStatus::Errored(format!(
                        "acp session/new failed: {err}"
                    )));
                }
                return Ok(());
            }
        };
        if created {
            shared.emit(ServiceMessage::AcpSessionCreated {
                sid: shared.sid.clone(),
                acp_session_id: active_session_id.to_string(),
            });
        }
        let cx_prompt = cx.clone();
        let shared = shared.clone();
        let prompt_capabilities = prompt_capabilities.clone();
        cx.spawn(async move {
            Self::apply_preferred_mode(&cx_prompt, &active_session_id, preferred_mode, &shared)
                .await;
            let prompt = PromptRequest::new(
                active_session_id,
                AcpDriver
                    .prompt_content_blocks(
                        &text,
                        context.as_deref(),
                        &attachments,
                        &prompt_capabilities,
                    )
                    .await,
            );
            let errored = match cx_prompt.send_request(prompt).block_task().await {
                Ok(_) => None,
                Err(err) => Some(err.to_string()),
            };
            shared.finish_prompt(my_gen, errored);
            Ok(())
        })
    }

    async fn apply_preferred_mode(
        cx: &ConnectionTo<Agent>,
        active_session_id: &SessionId,
        preferred_mode: Option<String>,
        shared: &Arc<AcpShared>,
    ) {
        let Some(mode_id) = preferred_mode else {
            return;
        };
        let available_mode = shared
            .projection
            .selection_snapshot()
            .await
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
            match tokio::time::timeout(
                std::time::Duration::from_secs(15),
                cx.send_request(SetSessionConfigOptionRequest::new(
                    active_session_id.clone(),
                    config_id.clone(),
                    mode_id.clone(),
                ))
                .block_task(),
            )
            .await
            {
                Ok(Ok(response)) => shared.projection.selected_config(AcpSelectedConfigInput {
                    config_id: Some(config_id.clone()),
                    value: mode_id,
                    config_options: response.config_options,
                }),
                Ok(Err(error)) => {
                    tracing::warn!(target: "acp", sid = %shared.sid, "initial mode selection failed: {error}");
                }
                Err(_) => {
                    tracing::warn!(target: "acp", sid = %shared.sid, "initial mode selection timed out");
                }
            }
        } else {
            match tokio::time::timeout(
                std::time::Duration::from_secs(15),
                cx.send_request(SetSessionModeRequest::new(
                    active_session_id.clone(),
                    mode_id.clone(),
                ))
                .block_task(),
            )
            .await
            {
                Ok(Ok(_)) => shared.projection.selected_config(AcpSelectedConfigInput {
                    config_id: None,
                    value: mode_id,
                    config_options: Vec::new(),
                }),
                Ok(Err(error)) => {
                    tracing::warn!(target: "acp", sid = %shared.sid, "initial mode selection failed: {error}");
                }
                Err(_) => {
                    tracing::warn!(target: "acp", sid = %shared.sid, "initial mode selection timed out");
                }
            }
        }
    }

    pub(super) async fn handle_set_config(
        cx: &ConnectionTo<Agent>,
        session_id: Option<&SessionId>,
        shared: &Arc<AcpShared>,
        request_id: u64,
        config_id: Option<String>,
        value: String,
    ) {
        let Some(sid) = session_id.cloned() else {
            shared.publish_config_selection_result(request_id, config_id.as_deref(), &value, false);
            return;
        };
        let result = if let Some(config_id) = config_id.as_ref() {
            tokio::time::timeout(
                std::time::Duration::from_secs(15),
                cx.send_request(SetSessionConfigOptionRequest::new(
                    sid,
                    config_id.clone(),
                    value.clone(),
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
            tokio::time::timeout(
                std::time::Duration::from_secs(15),
                cx.send_request(SetSessionModeRequest::new(sid, value.clone()))
                    .block_task(),
            )
            .await
            .map_err(|_| "set_mode timed out".to_string())
            .and_then(|res| res.map(|_| Vec::new()).map_err(|err| err.to_string()))
        };
        match result {
            Ok(config_options) => {
                shared.projection.selected_config(AcpSelectedConfigInput {
                    config_id: config_id.clone(),
                    value: value.clone(),
                    config_options,
                });
                shared.publish_config_selection_result(
                    request_id,
                    config_id.as_deref(),
                    &value,
                    true,
                );
            }
            Err(err) => {
                shared.publish_config_selection_result(
                    request_id,
                    config_id.as_deref(),
                    &value,
                    false,
                );
                tracing::warn!(target: "acp", sid = %shared.sid, "session config selection failed: {err}");
            }
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn encoded_media_rejects_fifo_and_symlink_without_blocking() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("img.png");
        std::fs::write(&target, b"png").unwrap();
        let link = dir.path().join("link.png");
        std::os::unix::fs::symlink(&target, &link).unwrap();
        let fifo = dir.path().join("pipe.png");
        let name = std::ffi::CString::new(fifo.as_os_str().as_encoded_bytes()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);

        assert!(
            runtime
                .block_on(AcpDriver::encoded_media(
                    link.to_string_lossy().into_owned(),
                    1024
                ))
                .is_none()
        );
        assert!(
            runtime
                .block_on(AcpDriver::encoded_media(
                    fifo.to_string_lossy().into_owned(),
                    1024
                ))
                .is_none()
        );
    }
}
