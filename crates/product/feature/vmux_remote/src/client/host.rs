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

use crate::client::actions::{
    ApproveCallIntent, AttachPathsIntent, CancelChatIntent, ChangeDraftIntent, EscapeChatIntent,
    MountInterestAdded, MountInterestKind, RemoveAttachmentIntent, SelectModelIntent,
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
        let mount = runtime.allocate_mount();
        let host = Self {
            runtime: runtime.clone(),
            mount,
        };
        (HostBinding::from(host), MountLease { runtime, mount })
    }

    fn send(&self, id: &str, bytes: &[u8]) -> Result<(), EventListenerError> {
        let decode_err = |_| EventListenerError::SerializePayload;
        match id {
            ChatSubmit::ID => {
                let HostPayload(payload) =
                    HostPayload::<ChatSubmit>::try_from(bytes).map_err(decode_err)?;
                self.runtime.send(SubmitPromptIntent { text: payload.text });
                Ok(())
            }
            ChatDraftChanged::ID => {
                let HostPayload(payload) =
                    HostPayload::<ChatDraftChanged>::try_from(bytes).map_err(decode_err)?;
                self.runtime.send(ChangeDraftIntent { text: payload.text });
                Ok(())
            }
            ChatRemoveAttachment::ID => {
                let HostPayload(payload) =
                    HostPayload::<ChatRemoveAttachment>::try_from(bytes).map_err(decode_err)?;
                self.runtime
                    .send(RemoveAttachmentIntent { path: payload.path });
                Ok(())
            }
            ChatCancel::ID | ChatStop::ID => {
                self.runtime.send(CancelChatIntent);
                Ok(())
            }
            ChatEscape::ID => {
                self.runtime.send(EscapeChatIntent);
                Ok(())
            }
            ChatApproval::ID => {
                let HostPayload(payload) =
                    HostPayload::<ChatApproval>::try_from(bytes).map_err(decode_err)?;
                self.runtime.send(ApproveCallIntent {
                    call_id: payload.call_id,
                    decision: payload.decision,
                });
                Ok(())
            }
            SelectModel::ID => {
                let HostPayload(payload) =
                    HostPayload::<SelectModel>::try_from(bytes).map_err(decode_err)?;
                self.runtime.send(SelectModelIntent {
                    model_id: payload.model_id,
                });
                Ok(())
            }
            SetAgentEffort::ID => {
                let HostPayload(payload) =
                    HostPayload::<SetAgentEffort>::try_from(bytes).map_err(decode_err)?;
                self.runtime.send(SetEffortIntent {
                    level: payload.level,
                });
                Ok(())
            }
            ChatAttachPaths::ID => {
                let HostPayload(payload) =
                    HostPayload::<ChatAttachPaths>::try_from(bytes).map_err(decode_err)?;
                self.runtime.send(AttachPathsIntent {
                    paths: payload.paths,
                });
                Ok(())
            }
            CommandBarPromptRequest::ID => {
                let HostPayload(request) =
                    HostPayload::<CommandBarPromptRequest>::try_from(bytes).map_err(decode_err)?;
                self.runtime.send(StartChatRequest {
                    text: request.text,
                    agent_url: request.target_url,
                });
                Ok(())
            }
            SwitchTabRequest::ID => {
                let HostPayload(request) =
                    HostPayload::<SwitchTabRequest>::try_from(bytes).map_err(decode_err)?;
                self.runtime.send(SwitchTabIntent {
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
    }
}

pub struct MountLease {
    runtime: RuntimeHandle,
    mount: MountId,
}

impl Drop for MountLease {
    fn drop(&mut self) {
        self.runtime.unmount(self.mount);
    }
}

impl From<MobileHost> for HostBinding {
    fn from(host: MobileHost) -> Self {
        let send_host = host.clone();
        let listen_host = host;
        HostBinding::new(PageHost {
            send: Box::new(move |id, bytes| send_host.send(id, bytes)),
            listen: Box::new(move |id, on_bytes: BytesListener| {
                match id {
                    MobileConnectionUiState::ID => {
                        listen_host.runtime.listen(
                            listen_host.mount,
                            MobileConnectionUiState::ID,
                            on_bytes,
                            RepublishMobileConnection,
                        );
                    }
                    MobileSessionUiState::ID => {
                        listen_host.runtime.listen(
                            listen_host.mount,
                            MobileSessionUiState::ID,
                            on_bytes,
                            RepublishMobileSession,
                        );
                    }
                    ChatUiState::ID => {
                        listen_host.runtime.send(MountInterestAdded {
                            mount: listen_host.mount,
                            kind: MountInterestKind::Chat,
                        });
                        listen_host.runtime.listen(
                            listen_host.mount,
                            ChatUiState::ID,
                            on_bytes,
                            RepublishChatUiState,
                        );
                    }
                    CommandBarUiState::ID => {
                        listen_host.runtime.listen(
                            listen_host.mount,
                            CommandBarUiState::ID,
                            on_bytes,
                            RepublishLauncher,
                        );
                    }
                    TeamUiState::ID => {
                        listen_host.runtime.send(MountInterestAdded {
                            mount: listen_host.mount,
                            kind: MountInterestKind::Team,
                        });
                        listen_host.runtime.listen(
                            listen_host.mount,
                            TeamUiState::ID,
                            on_bytes,
                            RepublishTeam,
                        );
                    }
                    _ => return Err(EventListenerError::Unsupported),
                }
                Ok(())
            }),
            ..PageHost::default()
        })
    }
}
