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

impl From<RuntimeHandle> for MobileHost {
    fn from(runtime: RuntimeHandle) -> Self {
        let mount = MountId::from(&runtime);
        Self { runtime, mount }
    }
}

impl From<MobileHost> for MountLease {
    fn from(host: MobileHost) -> Self {
        Self {
            runtime: host.runtime,
            mount: host.mount,
        }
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
        let _ = RuntimeHandle::from((&self.runtime, MountRetired(self.mount)));
    }
}

impl From<MobileHost> for SendHandler {
    fn from(host: MobileHost) -> Self {
        Box::new(move |id, bytes| {
            let err = |_| EventListenerError::SerializePayload;
            let rt = &host.runtime;
            match id {
                ChatSubmit::ID => {
                    let p = HostPayload::<ChatSubmit>::try_from(bytes).map_err(err)?.0;
                    let _ = RuntimeHandle::from((rt, SubmitPromptIntent { text: p.text }));
                }
                ChatDraftChanged::ID => {
                    let p = HostPayload::<ChatDraftChanged>::try_from(bytes)
                        .map_err(err)?
                        .0;
                    let _ = RuntimeHandle::from((rt, ChangeDraftIntent { text: p.text }));
                }
                ChatRemoveAttachment::ID => {
                    let p = HostPayload::<ChatRemoveAttachment>::try_from(bytes)
                        .map_err(err)?
                        .0;
                    let _ = RuntimeHandle::from((rt, RemoveAttachmentIntent { path: p.path }));
                }
                ChatCancel::ID | ChatStop::ID => {
                    let _ = RuntimeHandle::from((rt, CancelChatIntent));
                }
                ChatEscape::ID => {
                    let _ = RuntimeHandle::from((rt, EscapeChatIntent));
                }
                ChatApproval::ID => {
                    let p = HostPayload::<ChatApproval>::try_from(bytes).map_err(err)?.0;
                    let msg = ApproveCallIntent {
                        call_id: p.call_id,
                        decision: p.decision,
                    };
                    let _ = RuntimeHandle::from((rt, msg));
                }
                SelectModel::ID => {
                    let p = HostPayload::<SelectModel>::try_from(bytes).map_err(err)?.0;
                    let _ = RuntimeHandle::from((
                        rt,
                        SelectModelIntent {
                            model_id: p.model_id,
                        },
                    ));
                }
                SetAgentEffort::ID => {
                    let p = HostPayload::<SetAgentEffort>::try_from(bytes)
                        .map_err(err)?
                        .0;
                    let _ = RuntimeHandle::from((rt, SetEffortIntent { level: p.level }));
                }
                ChatAttachPaths::ID => {
                    let p = HostPayload::<ChatAttachPaths>::try_from(bytes)
                        .map_err(err)?
                        .0;
                    let _ = RuntimeHandle::from((rt, AttachPathsIntent { paths: p.paths }));
                }
                CommandBarPromptRequest::ID => {
                    let r = HostPayload::<CommandBarPromptRequest>::try_from(bytes)
                        .map_err(err)?
                        .0;
                    let msg = StartChatRequest {
                        text: r.text,
                        agent_url: r.target_url,
                    };
                    let _ = RuntimeHandle::from((rt, msg));
                }
                SwitchTabRequest::ID => {
                    let r = HostPayload::<SwitchTabRequest>::try_from(bytes)
                        .map_err(err)?
                        .0;
                    let _ = RuntimeHandle::from((rt, SwitchTabIntent { index: r.index }));
                }
                CommandBarDismissRequest::ID => {}
                CommandBarOpenRequest::ID
                | CommandBarInvokeRequest::ID
                | CommandBarExRequest::ID
                | CommandBarPickRequest::ID => return Err(EventListenerError::Unsupported),
                _ => return Err(EventListenerError::Unsupported),
            }
            Ok(())
        })
    }
}

impl From<MobileHost> for HostBinding {
    fn from(host: MobileHost) -> Self {
        let send_host = host.clone();
        let listen_host = host;
        HostBinding::from(PageHost {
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
                        let _ =
                            RuntimeHandle::from((&listen_host.runtime, RepublishMobileConnection));
                    }
                    MobileSessionUiState::ID => {
                        register(MobileSessionUiState::ID, on_bytes);
                        let _ = RuntimeHandle::from((&listen_host.runtime, RepublishMobileSession));
                    }
                    ChatUiState::ID => {
                        let _ = RuntimeHandle::from((
                            &listen_host.runtime,
                            MountInterestAdded {
                                mount: listen_host.mount,
                                kind: MountInterestKind::Chat,
                            },
                        ));
                        register(ChatUiState::ID, on_bytes);
                        let _ = RuntimeHandle::from((&listen_host.runtime, RepublishChatUiState));
                    }
                    CommandBarUiState::ID => {
                        register(CommandBarUiState::ID, on_bytes);
                        let _ = RuntimeHandle::from((&listen_host.runtime, RepublishLauncher));
                    }
                    TeamUiState::ID => {
                        let _ = RuntimeHandle::from((
                            &listen_host.runtime,
                            MountInterestAdded {
                                mount: listen_host.mount,
                                kind: MountInterestKind::Team,
                            },
                        ));
                        register(TeamUiState::ID, on_bytes);
                        let _ = RuntimeHandle::from((&listen_host.runtime, RepublishTeam));
                    }
                    _ => return Err(EventListenerError::Unsupported),
                }
                Ok(())
            }),
            ..PageHost::default()
        })
    }
}
