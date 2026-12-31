use std::fmt;

pub use crate::project::{ProjectBranch, ProjectDirectoryMatch, ProjectRow, ProjectRowKind};

#[vmux_api::contract(Default, Eq)]
pub struct SpacesListEvent {
    pub spaces: Vec<SpaceRow>,
    pub selected: u32,
}

#[vmux_api::ui_state_patch(Default)]
pub struct SpacesUiStatePatch {
    pub snapshot: Option<Box<SpacesListEvent>>,
    pub team: Option<Box<crate::team::TeamUiState>>,
    pub form: Option<Box<SpaceFormState>>,
}

#[vmux_api::ui_state(Default, patch = SpacesUiStatePatch, version = 2)]
pub struct SpacesUiState {
    pub snapshot: SpacesListEvent,
    pub team: crate::team::TeamUiState,
    pub form: SpaceFormState,
}

impl crate::UiStateProjection<SpacesUiStatePatch> for SpacesUiState {
    fn apply(&mut self, patch: SpacesUiStatePatch) {
        if let Some(snapshot) = patch.snapshot {
            self.snapshot = *snapshot;
        }
        if let Some(team) = patch.team {
            self.team = *team;
        }
        if let Some(form) = patch.form {
            self.form = *form;
        }
    }
}

#[vmux_api::contract(Default, Eq)]
pub struct SpaceFormState {
    pub open: bool,
    pub space_id: Option<String>,
    pub draft: String,
    pub suggestion: String,
}

#[vmux_api::contract(Default, Eq)]
pub struct SpaceRow {
    pub id: String,
    pub name: String,
    pub profile: String,
    pub is_active: bool,
    pub tab_count: u32,
    pub startup_dir: String,
    #[serde(default)]
    pub offline_only: bool,
}

impl fmt::Display for SpaceRow {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let source = if self.name.trim().is_empty() {
            &self.id
        } else {
            &self.name
        };
        for (index, segment) in source.split('/').enumerate() {
            if index > 0 {
                formatter.write_str(" / ")?;
            }
            let mut output = String::new();
            let mut capitalize = true;
            for character in segment.chars() {
                if character == '-' || character == '_' || character.is_whitespace() {
                    if !output.ends_with(' ') && !output.is_empty() {
                        output.push(' ');
                    }
                    capitalize = true;
                    continue;
                }
                if capitalize {
                    output.extend(character.to_uppercase());
                    capitalize = false;
                } else {
                    output.push(character);
                }
            }
            formatter.write_str(output.trim())?;
        }
        Ok(())
    }
}

#[vmux_api::ui_event(Default, Eq)]
#[cfg_attr(feature = "bevy", derive(bevy_ecs::message::Message))]
pub struct SpaceOpenPageRequest {
    pub create: bool,
}

#[vmux_api::ui_event(Eq)]
#[cfg_attr(feature = "bevy", derive(bevy_ecs::message::Message))]
pub struct SpaceAttachRequest {
    pub space_id: String,
}

#[vmux_api::ui_event(Eq)]
#[cfg_attr(feature = "bevy", derive(bevy_ecs::message::Message))]
pub struct SpaceDeleteRequest {
    pub space_id: String,
}

#[vmux_api::ui_event(Eq)]
#[cfg_attr(feature = "bevy", derive(bevy_ecs::message::Message))]
pub struct SpaceRenameRequest {
    pub space_id: String,
    pub name: String,
}

#[vmux_api::ui_event(Eq)]
#[cfg_attr(feature = "bevy", derive(bevy_ecs::message::Message))]
pub struct SpaceCreateRequest {
    pub name: String,
}

#[vmux_api::ui_event(Eq)]
#[cfg_attr(feature = "bevy", derive(bevy_ecs::message::Message))]
pub struct SpaceOfflineModeRequest {
    pub space_id: String,
    pub offline_only: bool,
}

#[vmux_api::ui_event(Default, Eq)]
pub struct SpaceFormOpenRequest {
    pub space_id: Option<String>,
    pub draft: String,
}

#[vmux_api::ui_event(Default, Eq)]
pub struct SpaceFormInputRequest {
    pub draft: String,
}

#[vmux_api::ui_event]
pub struct SpaceFormRegenerateRequest;

#[vmux_api::ui_event]
pub struct SpaceFormCloseRequest;

#[vmux_api::ui_event(Eq)]
pub struct ProjectActivateRequest {
    pub path: String,
    pub branch: String,
    pub checkout: String,
    pub pane_id: Option<u64>,
}

#[vmux_api::ui_event(Default, Eq)]
pub struct ProjectPickerRequest {
    pub current_dir: String,
    pub pane_id: Option<u64>,
}

#[vmux_api::ui_event(Eq)]
pub struct ProjectForgetRequest {
    pub path: String,
}

#[vmux_api::ui_event(Eq)]
pub struct ProjectRenameRequest {
    pub id: String,
    pub name: String,
}

#[vmux_api::ui_event(Eq)]
pub struct ProjectRemoveRequest {
    pub id: String,
}

#[vmux_api::ui_event(Default, Eq)]
pub struct ProjectTreeToggle {
    pub path: String,
    #[serde(default)]
    pub pane_id: String,
}

#[cfg(test)]
mod tests {
    use rkyv::rancor;

    use super::*;

    #[test]
    fn display_name_humanizes_slug_without_changing_storage() {
        let row = SpaceRow {
            id: "space-1".into(),
            name: "proxima-centauri-b/team_alpha".into(),
            ..Default::default()
        };

        assert_eq!(row.to_string(), "Proxima Centauri B / Team Alpha");
        assert_eq!(row.name, "proxima-centauri-b/team_alpha");
    }

    #[test]
    fn space_row_keeps_profile_and_active_state() {
        let row = SpaceRow {
            id: "work".to_string(),
            name: "Work".to_string(),
            profile: "Personal".to_string(),
            is_active: true,
            tab_count: 3,
            startup_dir: "~/work".to_string(),
            offline_only: true,
        };
        assert_eq!(row.profile, "Personal");
        assert!(row.is_active);
        assert!(row.offline_only);
        assert_eq!(row.tab_count, 3);
    }

    #[test]
    fn attach_event_carries_target_space_id() {
        let event = SpaceAttachRequest {
            space_id: "work".to_string(),
        };
        assert_eq!(
            event,
            SpaceAttachRequest {
                space_id: "work".to_string()
            }
        );
    }

    #[test]
    fn space_request_rkyv_roundtrip() {
        let original = SpaceRenameRequest {
            space_id: "work".to_string(),
            name: "Work".to_string(),
        };
        let bytes = rkyv::to_bytes::<rancor::Error>(&original).expect("serialize");
        let recovered =
            rkyv::from_bytes::<SpaceRenameRequest, rancor::Error>(&bytes).expect("deserialize");
        assert_eq!(original, recovered);
    }

    #[test]
    fn spaces_list_event_rkyv_roundtrip() {
        let original = SpacesListEvent {
            spaces: vec![SpaceRow {
                id: "work".to_string(),
                name: "Work".to_string(),
                profile: "Personal".to_string(),
                is_active: true,
                tab_count: 2,
                startup_dir: "~/work".to_string(),
                offline_only: true,
            }],
            selected: 0,
        };
        let bytes = rkyv::to_bytes::<rancor::Error>(&original).expect("serialize");
        let recovered =
            rkyv::from_bytes::<SpacesListEvent, rancor::Error>(&bytes).expect("deserialize");
        assert_eq!(original, recovered);
    }

    #[test]
    fn offline_mode_request_rkyv_roundtrip() {
        let original = SpaceOfflineModeRequest {
            space_id: "work".to_string(),
            offline_only: true,
        };
        let bytes = rkyv::to_bytes::<rancor::Error>(&original).expect("serialize");
        let recovered = rkyv::from_bytes::<SpaceOfflineModeRequest, rancor::Error>(&bytes)
            .expect("deserialize");
        assert_eq!(original, recovered);
    }
}
