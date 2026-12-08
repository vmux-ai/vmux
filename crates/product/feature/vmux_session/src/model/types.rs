use std::borrow::Borrow;
use std::path::PathBuf;

use bevy_ecs::prelude::*;
use bevy_reflect::Reflect;
use moonshine_save::prelude::Save;
use serde::{Deserialize, Serialize};
use vmux_api::session::SessionId;
use vmux_ecs::{Cwd, Description};

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq, Reflect)]
#[reflect(Component)]
#[require(Save, Cwd, Description, crate::Authentication, crate::Preparation)]
#[type_path = "vmux_session"]
pub struct Session;

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq, Reflect)]
#[reflect(Component)]
#[type_path = "vmux_session"]
pub struct SetupPending;

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct SessionDuplicate(pub Entity);

#[derive(Component, Default, Reflect)]
#[reflect(Component)]
#[require(Save)]
#[type_path = "vmux_session"]
#[vmux_api::string_id]
pub struct AgentId(pub String);

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct AgentFamily(String);

impl AgentFamily {
    pub fn of(agent: &str) -> Self {
        let normalized = agent.to_ascii_lowercase();
        if normalized.contains("codex") {
            return Self("codex".to_string());
        }
        if normalized.contains("claude") {
            return Self("claude".to_string());
        }
        if normalized.contains("mistral") || normalized.contains("vibe") {
            return Self("vibe".to_string());
        }
        Self(normalized)
    }

    pub fn name(&self, fallback: &str) -> String {
        match self.0.as_str() {
            "codex" => "Codex".to_string(),
            "claude" => "Claude".to_string(),
            "vibe" => "Mistral Vibe".to_string(),
            _ if !fallback.trim().is_empty() => fallback.to_string(),
            _ => self.0.clone(),
        }
    }
}

#[derive(Component, Default, Reflect)]
#[reflect(Component)]
#[type_path = "vmux_session"]
#[vmux_api::string_id]
pub struct StageId(pub String);

#[derive(Component, Clone, Debug, Default, PartialEq, Eq, Reflect, Serialize, Deserialize)]
#[reflect(Component)]
#[require(Save)]
#[type_path = "vmux_session"]
pub struct Stage(pub StageId);

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq, Reflect)]
#[reflect(Component)]
#[require(Save)]
#[type_path = "vmux_session"]
pub struct StageChangedAt(pub i64);

#[cfg(host)]
pub(super) struct StageChangedAtMut<'a>(pub(super) &'a mut StageChangedAt);

#[cfg(host)]
impl StageChangedAtMut<'_> {
    pub(super) fn record_transition(self, now: i64) {
        self.0.0 = now.max(self.0.0.saturating_add(1));
    }
}

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq, Reflect)]
#[reflect(Component)]
#[require(Save)]
#[type_path = "vmux_session"]
pub struct LocalTask;

#[derive(
    Component, Clone, Copy, Debug, Default, PartialEq, Eq, Reflect, Serialize, Deserialize,
)]
#[reflect(Component)]
#[require(Save)]
#[type_path = "vmux_session"]
pub struct LiveViewPolicy {
    pub terminal: bool,
    pub editor: bool,
    pub browser: bool,
}

impl LiveViewPolicy {
    pub const fn quiet() -> Self {
        Self {
            terminal: false,
            editor: false,
            browser: false,
        }
    }

    pub const fn live() -> Self {
        Self {
            terminal: true,
            editor: true,
            browser: true,
        }
    }
}

pub struct LiveViewPolicyOps(pub LiveViewPolicy);

impl LiveViewPolicyOps {
    pub const fn is_live(self) -> bool {
        self.0.terminal || self.0.editor || self.0.browser
    }

    pub const fn toggle_row(self, index: usize) -> Option<LiveViewPolicy> {
        match index {
            0 => {
                if self.is_live() {
                    Some(LiveViewPolicy::quiet())
                } else {
                    Some(LiveViewPolicy::live())
                }
            }
            1 => Some(LiveViewPolicy {
                terminal: !self.0.terminal,
                ..self.0
            }),
            2 => Some(LiveViewPolicy {
                editor: !self.0.editor,
                ..self.0
            }),
            3 => Some(LiveViewPolicy {
                browser: !self.0.browser,
                ..self.0
            }),
            _ => None,
        }
    }
}

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq, Reflect)]
#[reflect(Component)]
#[require(Save)]
#[type_path = "vmux_session"]
pub struct InitialPromptSubmitted;

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BackgroundWorkflow;

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq, Reflect)]
#[reflect(Component)]
#[require(Save, SourceUpdatedAt)]
#[type_path = "vmux_session"]
pub struct ProviderStage;

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq, Reflect)]
#[reflect(Component)]
#[require(Save, SourceUpdatedAt)]
#[type_path = "vmux_session"]
pub struct ProviderArchive;

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq, Reflect)]
#[reflect(Component)]
#[require(Save)]
#[type_path = "vmux_session"]
pub struct ProviderSessionTombstone;

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq, Reflect)]
#[reflect(Component)]
#[require(Save)]
#[type_path = "vmux_session"]
pub struct SourceUpdatedAt(pub i64);

#[derive(Component, Default, Reflect)]
#[reflect(Component)]
#[require(Save)]
#[type_path = "vmux_session"]
#[vmux_api::string_id]
pub struct ProviderKind(pub String);

impl Borrow<str> for ProviderKind {
    fn borrow(&self) -> &str {
        &self.0
    }
}

#[derive(Component, Default, Reflect)]
#[reflect(Component)]
#[require(Save)]
#[type_path = "vmux_session"]
#[vmux_api::string_id]
pub struct ProviderSessionId(pub String);

impl Borrow<str> for ProviderSessionId {
    fn borrow(&self) -> &str {
        &self.0
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ProviderSessionKey {
    pub kind: ProviderKind,
    pub id: ProviderSessionId,
}

impl ProviderSessionKey {
    pub fn new(kind: ProviderKind, id: ProviderSessionId) -> Self {
        Self { kind, id }
    }

    pub fn from_components(kind: &ProviderKind, id: &ProviderSessionId) -> Self {
        Self::new(kind.clone(), id.clone())
    }

    pub fn matches(&self, kind: &str, id: &str) -> bool {
        self.kind.0 == kind && self.id.0 == id
    }
}

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq, Reflect)]
#[reflect(Component)]
#[type_path = "vmux_session"]
pub struct StageDefinition;

#[derive(Message, Clone, Debug)]
pub struct CreateRequest {
    pub id: SessionId,
    pub(super) operation: Option<Entity>,
    pub(super) operation_id: Option<String>,
    pub name: String,
    pub description: String,
    pub cwd: PathBuf,
    pub agent: Option<AgentId>,
    pub(super) created_at: Option<i64>,
    pub(super) activated_at: Option<i64>,
    pub(super) local: bool,
}

impl CreateRequest {
    pub fn new(
        name: impl Into<String>,
        description: impl Into<String>,
        cwd: PathBuf,
        agent: Option<AgentId>,
    ) -> Self {
        Self::with_id(
            SessionId(uuid::Uuid::new_v4().to_string()),
            name,
            description,
            cwd,
            agent,
        )
    }

    pub fn with_id(
        id: SessionId,
        name: impl Into<String>,
        description: impl Into<String>,
        cwd: PathBuf,
        agent: Option<AgentId>,
    ) -> Self {
        Self {
            id,
            operation: None,
            operation_id: None,
            name: name.into(),
            description: description.into(),
            cwd,
            agent,
            created_at: None,
            activated_at: None,
            local: true,
        }
    }

    pub fn with_operation_id(mut self, operation_id: impl Into<String>) -> Self {
        self.operation_id = Some(operation_id.into());
        self
    }

    pub fn imported(
        name: impl Into<String>,
        description: impl Into<String>,
        cwd: PathBuf,
        agent: AgentId,
        created_at: i64,
        activated_at: i64,
    ) -> Self {
        Self {
            id: SessionId(uuid::Uuid::new_v4().to_string()),
            operation: None,
            operation_id: None,
            name: name.into(),
            description: description.into(),
            cwd,
            agent: Some(agent),
            created_at: Some(created_at),
            activated_at: Some(activated_at),
            local: false,
        }
    }

    pub(crate) fn leased(mut self, operation: Entity) -> Self {
        self.operation = Some(operation);
        self
    }
}

#[derive(EntityEvent, Clone, Debug)]
pub struct Created {
    #[event_target]
    pub entity: Entity,
    pub id: SessionId,
}

#[derive(Message, Clone, Debug)]
pub struct RenameRequest {
    pub id: SessionId,
    pub name: String,
}

#[derive(Message, Clone, Debug)]
pub struct DescriptionUpdateRequest {
    pub id: SessionId,
    pub description: String,
}

#[derive(Message, Clone, Debug)]
pub struct StageChangeRequest {
    pub id: SessionId,
    pub stage: StageId,
}

#[derive(Message, Clone, Debug)]
pub struct ArchiveRequest {
    pub id: SessionId,
    pub archived_at: Option<i64>,
}

#[derive(Message, Clone, Debug)]
pub struct ProviderArchiveRequest {
    pub kind: ProviderKind,
    pub id: ProviderSessionId,
    pub archived: bool,
    pub source_updated_at: i64,
    pub native: bool,
}

#[derive(Message, Clone, Debug)]
pub struct ProviderArchiveWriteRequest {
    pub kind: ProviderKind,
    pub id: ProviderSessionId,
    pub archived: bool,
    pub revision: u64,
}

#[derive(Message, Clone, Debug)]
pub struct ProviderArchiveCompleted {
    pub kind: ProviderKind,
    pub id: ProviderSessionId,
    pub archived: bool,
    pub revision: u64,
    pub success: bool,
}

#[derive(Message, Clone, Debug)]
pub struct ProviderSessionRestoreRequest {
    pub keys: Vec<ProviderSessionKey>,
}

#[derive(Message, Clone, Debug)]
pub struct ProviderStageChangeRequest {
    pub kind: ProviderKind,
    pub id: ProviderSessionId,
    pub stage: StageId,
    pub source_updated_at: i64,
}

#[derive(Message, Clone, Debug, Default)]
pub struct CleanupRequest {
    pub sessions: Vec<SessionId>,
    pub providers: Vec<ProviderSessionKey>,
}

#[derive(Component, Clone, Debug, Default, PartialEq, Eq, Reflect, Serialize, Deserialize)]
#[reflect(Component)]
#[require(Save)]
#[type_path = "vmux_session"]
pub struct SessionMcpScope {
    pub disabled_servers: Vec<String>,
}

pub struct SessionMcpScopeOps<'a>(pub &'a SessionMcpScope);

impl SessionMcpScopeOps<'_> {
    pub fn is_enabled(self, id: &str) -> bool {
        !self.0.disabled_servers.iter().any(|entry| entry == id)
    }
}

pub struct SessionMcpScopeMut<'a>(pub &'a mut SessionMcpScope);

impl SessionMcpScopeMut<'_> {
    pub fn toggle(self, id: &str) -> bool {
        let trimmed = id.trim();
        if trimmed.is_empty() {
            return true;
        }
        if let Some(pos) = self
            .0
            .disabled_servers
            .iter()
            .position(|entry| entry == trimmed)
        {
            self.0.disabled_servers.remove(pos);
            true
        } else {
            self.0.disabled_servers.push(trimmed.to_string());
            self.0.disabled_servers.sort();
            self.0.disabled_servers.dedup();
            false
        }
    }
}

#[derive(EntityEvent, Clone, Copy, Debug)]
pub struct Cleanup {
    #[event_target]
    pub entity: Entity,
}
