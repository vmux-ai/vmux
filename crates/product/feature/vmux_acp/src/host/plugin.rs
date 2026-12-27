use bevy_app::prelude::*;
use vmux_contract::agent::SwapStackSession;
use vmux_contract::notify::{AgentAttention, BellReceived, OsNotify};
use vmux_contract::store::WorkspaceStoredPlugin;
use vmux_ecs::PageOpenRequest;

use crate::AcpSessionId;
use crate::host::event::{AgentRequestInput, AgentToolCallRequest};

pub struct AcpPlugin;

impl Plugin for AcpPlugin {
    fn build(&self, app: &mut App) {
        app.world_mut().get_resource_or_insert_with(|| {
            super::acp::environment::AcpEnvConfig::from(super::acp::environment::ProcessAcpEnv)
        });
        app.add_plugins(crate::AgentSettingsPlugin)
            .add_plugins((
                super::acp::ConfigPlugin,
                super::runtime::RuntimePlugin,
                super::command_bar::CommandBarPlugin,
                super::approval::ApprovalPlugin,
                super::attach::AttachPlugin,
                super::attention::AttentionPlugin,
                super::command::CommandPlugin,
                super::continuation::ContinuationPlugin,
                super::external::ExternalPlugin,
                super::follow::FollowPlugin,
                super::handoff::HandoffPlugin,
                super::ingress::IngressPlugin,
                super::navigation::NavigationPlugin,
                super::tidy::TidyPlugin,
                super::toast::ToastPlugin,
            ))
            .add_plugins((
                super::plan::PlanPlugin,
                super::onboarding::OnboardingPlugin,
                super::local_models::LocalModelsPlugin,
                super::credentials::CredentialsPlugin,
                WorkspaceStoredPlugin::<AcpSessionId>::default(),
            ))
            .add_message::<AgentRequestInput>()
            .add_message::<AgentToolCallRequest>()
            .add_message::<SwapStackSession>()
            .add_message::<BellReceived>()
            .add_message::<AgentAttention>()
            .add_message::<OsNotify>()
            .init_resource::<bevy_ecs::message::Messages<PageOpenRequest>>();
    }
}
