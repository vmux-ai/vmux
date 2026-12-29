use vmux_api::BinEvent;
use vmux_api::command_bar::{
    CommandBarUiState, DismissRequest as CommandBarDismissRequest,
    ExRequest as CommandBarExRequest, InvokeRequest as CommandBarInvokeRequest,
    OpenRequest as CommandBarOpenRequest, PickRequest as CommandBarPickRequest,
    PromptRequest as CommandBarPromptRequest, SwitchTabRequest,
};
use vmux_api::prompt_media::ChatAttachPaths;
use vmux_api::team::TeamUiState;
use vmux_contract::launcher::RepublishLauncher;
use vmux_contract::session::event::{
    ChatApproval, ChatCancel, ChatDraftChanged, ChatEscape, ChatRemoveAttachment, ChatStop,
    ChatSubmit, SelectModel, SetAgentEffort,
};
use vmux_contract::session::remote::RepublishChatUiState;
use vmux_contract::session::state::ChatUiState;
use vmux_contract::team::RepublishTeam;
use vmux_ui::hooks::EventListenerError;
use vmux_ui::hooks::transport::{BytesListener, HostBinding, HostPayload, PageHost};
use vmux_ui::transport::SendHandler;

use crate::client::actions::{
    ApproveCallIntent, AttachPathsIntent, CancelChatIntent, ChangeDraftIntent, EscapeChatIntent,
    MountInterestAdded, MountInterestKind, MountRetired, RemoveAttachmentIntent, SelectModelIntent,
    SetEffortIntent, SubmitPromptIntent,
};
use crate::client::presentation::{
    MobileConnectionUiState, MobileSessionUiState, RepublishMobileConnection,
    RepublishMobileSession,
};
use crate::client::runtime::{MountId, RuntimeHandle};
use crate::client::session::{StartChatRequest, SwitchTabIntent};

#[derive(Clone)]
pub struct MobileHost {
    runtime: RuntimeHandle,
    mount: MountId,
}

impl MobileHost {
    pub fn mount(runtime: RuntimeHandle) -> (HostBinding, MountLease) {
        let mount = MountId::from(&runtime);
        let host = Self {
            runtime: runtime.clone(),
            mount,
        };
        (HostBinding::from(host), MountLease { runtime, mount })
    }
}

pub struct MountLease {
    runtime: RuntimeHandle,
    mount: MountId,
}

impl Drop for MountLease {
    fn drop(&mut self) {
        {
            let mut listeners = self.runtime.0.listeners.borrow_mut();
            listeners.live_mounts.remove(&self.mount);
            listeners.slots.retain(|_, entries| {
                entries.retain(|(entry_mount, _)| *entry_mount != self.mount);
                !entries.is_empty()
            });
        }
        self.runtime.send(MountRetired(self.mount));
    }
}

impl From<MobileHost> for SendHandler {
    fn from(host: MobileHost) -> Self {
        Box::new(move |id, bytes| {
            let decode_err = |_| EventListenerError::SerializePayload;
            match id {
                ChatSubmit::ID => {
                    let HostPayload(payload) =
                        HostPayload::<ChatSubmit>::try_from(bytes).map_err(decode_err)?;
                    host.runtime.send(SubmitPromptIntent { text: payload.text });
                    Ok(())
                }
                ChatDraftChanged::ID => {
                    let HostPayload(payload) =
                        HostPayload::<ChatDraftChanged>::try_from(bytes).map_err(decode_err)?;
                    host.runtime.send(ChangeDraftIntent { text: payload.text });
                    Ok(())
                }
                ChatRemoveAttachment::ID => {
                    let HostPayload(payload) =
                        HostPayload::<ChatRemoveAttachment>::try_from(bytes).map_err(decode_err)?;
                    host.runtime
                        .send(RemoveAttachmentIntent { path: payload.path });
                    Ok(())
                }
                ChatCancel::ID | ChatStop::ID => {
                    host.runtime.send(CancelChatIntent);
                    Ok(())
                }
                ChatEscape::ID => {
                    host.runtime.send(EscapeChatIntent);
                    Ok(())
                }
                ChatApproval::ID => {
                    let HostPayload(payload) =
                        HostPayload::<ChatApproval>::try_from(bytes).map_err(decode_err)?;
                    host.runtime.send(ApproveCallIntent {
                        call_id: payload.call_id,
                        decision: payload.decision,
                    });
                    Ok(())
                }
                SelectModel::ID => {
                    let HostPayload(payload) =
                        HostPayload::<SelectModel>::try_from(bytes).map_err(decode_err)?;
                    host.runtime.send(SelectModelIntent {
                        model_id: payload.model_id,
                    });
                    Ok(())
                }
                SetAgentEffort::ID => {
                    let HostPayload(payload) =
                        HostPayload::<SetAgentEffort>::try_from(bytes).map_err(decode_err)?;
                    host.runtime.send(SetEffortIntent {
                        level: payload.level,
                    });
                    Ok(())
                }
                ChatAttachPaths::ID => {
                    let HostPayload(payload) =
                        HostPayload::<ChatAttachPaths>::try_from(bytes).map_err(decode_err)?;
                    host.runtime.send(AttachPathsIntent {
                        paths: payload.paths,
                    });
                    Ok(())
                }
                CommandBarPromptRequest::ID => {
                    let HostPayload(request) =
                        HostPayload::<CommandBarPromptRequest>::try_from(bytes)
                            .map_err(decode_err)?;
                    host.runtime.send(StartChatRequest {
                        text: request.text,
                        agent_url: request.target_url,
                    });
                    Ok(())
                }
                SwitchTabRequest::ID => {
                    let HostPayload(request) =
                        HostPayload::<SwitchTabRequest>::try_from(bytes).map_err(decode_err)?;
                    host.runtime.send(SwitchTabIntent {
                        index: request.index,
                    });
                    Ok(())
                }
                CommandBarDismissRequest::ID => Ok(()),
                CommandBarOpenRequest::ID
                | CommandBarInvokeRequest::ID
                | CommandBarExRequest::ID
                | CommandBarPickRequest::ID => Err(EventListenerError::Unsupported),
                _ => Err(EventListenerError::Unsupported),
            }
        })
    }
}

impl From<MobileHost> for HostBinding {
    fn from(host: MobileHost) -> Self {
        let send_host = host.clone();
        let listen_host = host;
        HostBinding::new(PageHost {
            send: SendHandler::from(send_host),
            listen: Box::new(move |id, on_bytes: BytesListener| {
                let register = |slot_id: &str, listener: BytesListener| {
                    let mut listeners = listen_host.runtime.0.listeners.borrow_mut();
                    listeners.live_mounts.insert(listen_host.mount);
                    let entries = listeners.slots.entry(slot_id.to_string()).or_default();
                    for (existing_mount, existing_listener) in entries.iter_mut() {
                        if *existing_mount == listen_host.mount {
                            *existing_listener = listener;
                            return;
                        }
                    }
                    entries.push((listen_host.mount, listener));
                };
                match id {
                    MobileConnectionUiState::ID => {
                        register(MobileConnectionUiState::ID, on_bytes);
                        listen_host.runtime.send(RepublishMobileConnection);
                    }
                    MobileSessionUiState::ID => {
                        register(MobileSessionUiState::ID, on_bytes);
                        listen_host.runtime.send(RepublishMobileSession);
                    }
                    ChatUiState::ID => {
                        listen_host.runtime.send(MountInterestAdded {
                            mount: listen_host.mount,
                            kind: MountInterestKind::Chat,
                        });
                        register(ChatUiState::ID, on_bytes);
                        listen_host.runtime.send(RepublishChatUiState);
                    }
                    CommandBarUiState::ID => {
                        register(CommandBarUiState::ID, on_bytes);
                        listen_host.runtime.send(RepublishLauncher);
                    }
                    TeamUiState::ID => {
                        listen_host.runtime.send(MountInterestAdded {
                            mount: listen_host.mount,
                            kind: MountInterestKind::Team,
                        });
                        register(TeamUiState::ID, on_bytes);
                        listen_host.runtime.send(RepublishTeam);
                    }
                    _ => return Err(EventListenerError::Unsupported),
                }
                Ok(())
            }),
            ..PageHost::default()
        })
    }
}
