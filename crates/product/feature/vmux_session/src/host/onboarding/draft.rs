use bevy_app::{App, Plugin, PostUpdate, Startup};
use bevy_ecs::prelude::*;
use vmux_ecs::profile::CurrentProfile;

use super::OnboardingPhase;
use crate::onboarding::{AgentOption, SetupReply};
use crate::preferences::codec::{StoredOnboarding, StoredSetupReply};

pub(super) struct DraftPlugin;

impl Plugin for DraftPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, load)
            .add_systems(PostUpdate, providers.in_set(OnboardingPhase::Providers))
            .add_systems(PostUpdate, save.in_set(OnboardingPhase::Save));
    }
}

#[derive(Message)]
pub struct ProvidersChanged(pub Vec<AgentOption>);

#[derive(Component, Default)]
pub(super) struct Catalog(pub(super) Vec<AgentOption>);

#[derive(Component, serde::Serialize, serde::Deserialize)]
pub(super) struct Draft {
    #[serde(default)]
    pub(super) schema: u8,
    #[serde(default)]
    pub(super) agent_id: String,
    #[serde(default)]
    pub(super) session_id: String,
    #[serde(default)]
    pub(super) paused: bool,
    #[serde(default)]
    pub(super) setup_started: bool,
    #[serde(default)]
    pub(super) replies: Vec<SetupReply>,
    #[serde(default)]
    pub(super) key_entry_requested: bool,
    #[serde(skip)]
    pub(super) starting: bool,
    #[serde(skip)]
    pub(super) failed: bool,
    #[serde(skip)]
    pub(super) dirty: bool,
}

impl Default for Draft {
    fn default() -> Self {
        Self {
            schema: 2,
            agent_id: String::new(),
            session_id: String::new(),
            paused: false,
            setup_started: false,
            replies: Vec::new(),
            key_entry_requested: false,
            starting: false,
            failed: false,
            dirty: false,
        }
    }
}

pub(super) struct DraftRecord<'a>(pub(super) &'a mut Draft);

impl DraftRecord<'_> {
    pub(super) fn reply(&mut self, label_key: &str, value: &str) {
        if self.0.replies.len() == 64 {
            self.0.replies.remove(0);
        }
        self.0.replies.push(SetupReply {
            label_key: label_key.to_string(),
            value: value.to_string(),
        });
        self.0.dirty = true;
    }
}

pub(super) struct DraftTitle<'a>(pub(super) &'a Draft, pub(super) &'a Catalog);

impl DraftTitle<'_> {
    pub(super) fn text(&self) -> String {
        match self.1.0.iter().find(|agent| agent.id == self.0.agent_id) {
            Some(agent) if self.0.setup_started => vmux_ui::i18n::translate_with(
                "onboarding-setup-agent",
                &[(
                    "agent",
                    vmux_ui::i18n::TranslationValue::String(&agent.name),
                )],
            ),
            _ => vmux_ui::i18n::translate("onboarding-setup"),
        }
    }
}

#[derive(Component)]
pub(super) struct Entered;

impl From<StoredOnboarding> for Draft {
    fn from(stored: StoredOnboarding) -> Self {
        let mut draft = Self {
            schema: stored.schema,
            agent_id: stored.agent_id,
            session_id: stored.session_id,
            paused: stored.paused,
            setup_started: stored.setup_started,
            replies: stored
                .replies
                .into_iter()
                .map(|reply| SetupReply {
                    label_key: reply.label_key,
                    value: reply.value,
                })
                .collect(),
            key_entry_requested: stored.key_entry_requested,
            starting: false,
            failed: false,
            dirty: false,
        };
        if draft.schema != 2 {
            draft.schema = 2;
            draft.session_id.clear();
            draft.dirty = true;
        }
        draft
    }
}

impl From<&Draft> for StoredOnboarding {
    fn from(draft: &Draft) -> Self {
        Self {
            schema: draft.schema,
            agent_id: draft.agent_id.clone(),
            session_id: draft.session_id.clone(),
            paused: draft.paused,
            setup_started: draft.setup_started,
            replies: draft
                .replies
                .iter()
                .map(|reply| StoredSetupReply {
                    label_key: reply.label_key.clone(),
                    value: reply.value.clone(),
                })
                .collect(),
            key_entry_requested: draft.key_entry_requested,
        }
    }
}

fn load(profile: CurrentProfile, mut commands: Commands) {
    let draft = match profile.paths() {
        Some(paths) => {
            let path = paths.storage().session_preferences();
            match crate::driver::preferences::OnboardingFile::load_onboarding(&path) {
                Ok(stored) => Draft::from(stored),
                Err(error) => {
                    tracing::warn!("agent setup could not be loaded: {error}");
                    Draft::default()
                }
            }
        }
        None => Draft::default(),
    };
    commands.spawn((
        Name::new("Agent setup"),
        draft,
        Catalog::default(),
        vmux_command::ContributedPage {
            id: "conversation-setup".into(),
            rank: 1000,
            page: vmux_api::command_bar::CommandBarPage {
                url: "vmux://start/onboarding/agent".into(),
                title: vmux_ui::i18n::translate("onboarding-setup"),
                keywords: vec![
                    "onboarding".into(),
                    "setup".into(),
                    "agent".into(),
                    "install".into(),
                ],
                ..Default::default()
            },
        },
    ));
}

fn providers(mut updates: MessageReader<ProvidersChanged>, mut catalogs: Query<&mut Catalog>) {
    let Ok(mut catalog) = catalogs.single_mut() else {
        return;
    };
    for update in updates.read() {
        if catalog.0 != update.0 {
            catalog.0.clone_from(&update.0);
        }
    }
}

fn save(profile: CurrentProfile, mut drafts: Query<&mut Draft>) {
    let Ok(mut draft) = drafts.single_mut() else {
        return;
    };
    if !draft.dirty {
        return;
    }
    let Some(paths) = profile.paths() else {
        return;
    };
    let stored = StoredOnboarding::from(&*draft);
    let result = crate::driver::preferences::OnboardingFile::save_onboarding(
        &paths.storage().session_preferences(),
        &stored,
    );
    match result {
        Ok(()) => draft.dirty = false,
        Err(error) => tracing::warn!("agent setup could not be saved: {error}"),
    }
}
