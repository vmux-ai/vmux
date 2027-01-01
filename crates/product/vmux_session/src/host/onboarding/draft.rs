use std::path::PathBuf;

use bevy_app::{App, Plugin, PostUpdate, Startup};
use bevy_ecs::prelude::*;
use vmux_api::command_bar::CommandBarPage;
pub use vmux_contract::session::surface::ProvidersChanged;
use vmux_manifest::command::ContributedPage;
use vmux_profile::{ActiveProfileQuery, StateDirectory};
use vmux_ui::i18n;

use super::OnboardingPhase;
use crate::onboarding::{AgentOption, SetupReply};
use crate::preferences::codec::{StoredOnboarding, StoredSetupReply};
use crate::preferences::file::{OnboardingFile, OnboardingSave};

pub(super) struct DraftPlugin;

impl Plugin for DraftPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, load)
            .add_systems(PostUpdate, providers.in_set(OnboardingPhase::Providers))
            .add_systems(PostUpdate, save.in_set(OnboardingPhase::Save));
    }
}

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

#[derive(Component)]
#[component(storage = "SparseSet")]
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

fn load(profiles: Query<ActiveProfileQuery>, mut commands: Commands) {
    let draft = match profiles.single() {
        Ok(profile) => {
            let path = PathBuf::from(StateDirectory(&profile.directories.0))
                .join("session-preferences.ron");
            match StoredOnboarding::try_from(OnboardingFile(&path)) {
                Ok(stored) => Draft::from(stored),
                Err(error) => {
                    tracing::warn!("agent setup could not be loaded: {error}");
                    Draft::default()
                }
            }
        }
        Err(_) => Draft::default(),
    };
    commands.spawn((
        Name::new("Agent setup"),
        draft,
        Catalog::default(),
        ContributedPage {
            id: "conversation-setup".into(),
            rank: 1000,
            page: CommandBarPage {
                url: "vmux://start/onboarding/agent".into(),
                title: i18n::translate("onboarding-setup"),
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

fn providers(
    mut updates: PopulatedMessageReader<ProvidersChanged>,
    If(mut catalog): If<Single<&mut Catalog>>,
) {
    for update in updates.read() {
        if catalog.0 != update.0 {
            catalog.0.clone_from(&update.0);
        }
    }
}

fn save(If(profile): If<Single<ActiveProfileQuery>>, If(draft): If<Single<&mut Draft>>) {
    let mut draft = draft.into_inner();
    if !draft.dirty {
        return;
    }
    let stored = StoredOnboarding::from(&*draft);
    let path =
        PathBuf::from(StateDirectory(&profile.directories.0)).join("session-preferences.ron");
    let result = <()>::try_from(OnboardingSave {
        path: &path,
        onboarding: &stored,
    });
    match result {
        Ok(()) => draft.dirty = false,
        Err(error) => tracing::warn!("agent setup could not be saved: {error}"),
    }
}
