use bevy_ecs::prelude::*;
use vmux_ecs::profile::CurrentProfile;

use crate::onboarding::{AgentOption, SetupReply};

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

pub(super) struct DraftOps;

impl DraftOps {
    pub(super) fn reply(draft: &mut Draft, label_key: &str, value: &str) {
        if draft.replies.len() == 64 {
            draft.replies.remove(0);
        }
        draft.replies.push(SetupReply {
            label_key: label_key.to_string(),
            value: value.to_string(),
        });
        draft.dirty = true;
    }

    pub(super) fn title(draft: &Draft, catalog: &Catalog) -> String {
        match catalog.0.iter().find(|agent| agent.id == draft.agent_id) {
            Some(agent) if draft.setup_started => vmux_ui::i18n::translate_with(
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

pub(super) fn load(profile: CurrentProfile, mut commands: Commands) {
    let draft = match profile.paths() {
        Some(paths) => {
            let path = paths.profile().join("onboarding.json");
            match std::fs::read(&path)
                .ok()
                .and_then(|bytes| serde_json::from_slice::<Draft>(&bytes).ok())
            {
                Some(mut draft) => {
                    if draft.schema != 2 {
                        draft.schema = 2;
                        draft.session_id.clear();
                        draft.dirty = true;
                    }
                    draft
                }
                None => Draft::default(),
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

pub(super) fn providers(
    mut updates: MessageReader<ProvidersChanged>,
    mut catalogs: Query<&mut Catalog>,
) {
    let Ok(mut catalog) = catalogs.single_mut() else {
        return;
    };
    for update in updates.read() {
        if catalog.0 != update.0 {
            catalog.0.clone_from(&update.0);
        }
    }
}

pub(super) fn save(profile: CurrentProfile, mut drafts: Query<&mut Draft>) {
    let Ok(mut draft) = drafts.single_mut() else {
        return;
    };
    if !draft.dirty {
        return;
    }
    let Some(paths) = profile.paths() else {
        return;
    };
    let result = serde_json::to_vec(&*draft)
        .map_err(|error| error.to_string())
        .and_then(|bytes| {
            vmux_path::AtomicFile::write(&paths.profile().join("onboarding.json"), &bytes)
                .map_err(|error| error.to_string())
        });
    match result {
        Ok(()) => draft.dirty = false,
        Err(error) => bevy::log::warn!("agent setup could not be saved: {error}"),
    }
}
