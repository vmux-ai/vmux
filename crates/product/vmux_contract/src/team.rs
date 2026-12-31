use bevy_ecs::prelude::{Component, Message};
use vmux_api::team::{TeamMemberRow, TeamUiState};
use vmux_ecs::CommandCaller;

pub use vmux_api::avatar::AvatarSpec;

#[derive(Component, Message, Clone, Default, PartialEq)]
#[component(immutable)]
pub struct Members(pub Vec<TeamMemberRow>);

#[derive(Message, Clone, Copy, Debug, Default)]
pub struct RepublishTeam;

#[derive(Component, Clone, Debug)]
pub struct Profile {
    pub name: String,
    pub avatar: AvatarSpec,
    pub icon: Option<String>,
}

#[derive(Component, Clone, Copy, Debug)]
#[require(CommandCaller)]
pub struct User;

#[derive(Component, Clone, Copy, Debug)]
pub struct Tester;

#[derive(Component, Clone, Debug)]
pub struct Agent {
    pub sid: String,
}

#[derive(Component, Clone, Debug, Default, PartialEq)]
pub struct TeamProjection(pub TeamUiState);

impl Default for Profile {
    fn default() -> Self {
        Self {
            name: "You".into(),
            avatar: AvatarSpec::default(),
            icon: None,
        }
    }
}

impl From<String> for Profile {
    fn from(name: String) -> Self {
        let avatar = AvatarSpec::from(name.as_str());
        Self {
            name,
            avatar,
            icon: None,
        }
    }
}

impl From<(&str, &str)> for Profile {
    fn from((name, seed): (&str, &str)) -> Self {
        Self {
            name: name.to_string(),
            avatar: AvatarSpec::from((name, seed)),
            icon: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn user_profile_has_default_name() {
        assert_eq!(Profile::default().name, "You");
    }

    #[test]
    fn registry_avatar_derives_initials_and_stable_color() {
        let a = AvatarSpec::from(("Mistral Vibe", "mistral-vibe"));
        assert_eq!(a.initials, "MV");
        assert_eq!(a.color, "#ff7000");
        assert_eq!(a.color, AvatarSpec::from(("X", "mistral-vibe")).color);
        assert!(a.color.starts_with('#') && a.color.len() == 7);
    }

    #[test]
    fn registry_color_differs_by_seed() {
        assert_ne!(
            AvatarSpec::from(("A", "claude-acp")).color,
            AvatarSpec::from(("A", "mistral-vibe")).color
        );
    }

    #[test]
    fn registry_profile_uses_name() {
        assert_eq!(
            Profile::from(("Claude Agent", "claude-acp")).name,
            "Claude Agent"
        );
    }
}
