use std::env;

use bevy_app::{App, Plugin, Startup, Update};
use bevy_ecs::prelude::{Commands, Component, Entity, MessageReader, Name, Resource, Single, With};
use vmux_ecs::notify::OsNotify;

use crate::platform::{
    NotificationAuthRequested, NotificationBatch, PlatformQuery, PostedNotifications,
};

#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NotificationEnvConfig {
    pub disabled: bool,
}

struct ProcessNotificationEnv;

impl From<ProcessNotificationEnv> for NotificationEnvConfig {
    fn from(_: ProcessNotificationEnv) -> Self {
        let mut disabled = false;
        for (key, value) in env::vars() {
            if matches!(
                key.as_str(),
                "VMUX_DISABLE_NOTIFICATIONS" | "VMUX_TEST" | "VMUX_DEMO_ISOLATED"
            ) && (value == "1" || value.eq_ignore_ascii_case("true"))
            {
                disabled = true;
            }
        }
        Self { disabled }
    }
}

#[derive(Component, Clone, Debug)]
pub struct NotificationConfig {
    pub identifier_prefix: String,
    pub disabled: bool,
}

impl Default for NotificationConfig {
    fn default() -> Self {
        Self {
            identifier_prefix: String::from("vmux"),
            disabled: false,
        }
    }
}

#[derive(Default, Clone, Debug)]
pub struct NotificationPlugin {
    config: NotificationConfig,
}

impl NotificationPlugin {
    pub fn with_prefix(prefix: impl Into<String>) -> Self {
        Self {
            config: NotificationConfig {
                identifier_prefix: prefix.into(),
                disabled: false,
            },
        }
    }
}

impl Plugin for NotificationPlugin {
    fn build(&self, app: &mut App) {
        let env_disabled = app
            .world_mut()
            .get_resource_or_insert_with(|| NotificationEnvConfig::from(ProcessNotificationEnv))
            .disabled;
        let mut config = self.config.clone();
        if env_disabled {
            config.disabled = true;
        }
        let existing_config = app
            .world_mut()
            .query_filtered::<Entity, With<NotificationConfig>>()
            .iter(app.world())
            .next();
        if let Some(entity) = existing_config {
            if let Some(mut existing) = app.world_mut().get_mut::<NotificationConfig>(entity) {
                *existing = config;
            }
        } else {
            app.world_mut()
                .spawn((Name::new("Notification config"), config));
        }
        app.add_message::<OsNotify>()
            .add_systems(Startup, (spawn_sequence, request_notification_auth))
            .add_systems(Update, post_os_notifications);
    }
}

#[derive(Component, Default)]
struct NotificationSequence(u64);

fn spawn_sequence(mut commands: Commands) {
    commands.spawn((
        Name::new("OS notification sequence"),
        NotificationSequence::default(),
    ));
}

fn request_notification_auth(config: Single<&NotificationConfig>) {
    if !config.disabled {
        let _ = NotificationAuthRequested::from(PlatformQuery(()));
    }
}

fn post_os_notifications(
    mut reader: MessageReader<OsNotify>,
    mut sequence: Single<&mut NotificationSequence>,
    config: Single<&NotificationConfig>,
) {
    if config.disabled {
        reader.clear();
        return;
    }
    let events: Vec<OsNotify> = reader.read().cloned().collect();
    if events.is_empty() {
        return;
    }
    let _ = PostedNotifications::from(NotificationBatch {
        events: &events,
        next_id: || {
            let seq = sequence.0;
            sequence.0 = sequence.0.wrapping_add(1);
            format!("{}-{seq}", config.identifier_prefix)
        },
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plugin_spawns_sequence_with_configured_prefix() {
        let mut app = App::new();
        app.add_plugins(NotificationPlugin::with_prefix("studio"));
        app.update();

        let config = app
            .world_mut()
            .query::<&NotificationConfig>()
            .single(app.world())
            .expect("single NotificationConfig");
        assert_eq!(config.identifier_prefix, "studio");
        assert_eq!(
            app.world_mut()
                .query::<&NotificationSequence>()
                .iter(app.world())
                .count(),
            1
        );
    }

    #[test]
    fn plugin_respects_injected_notification_env_config() {
        let mut app = App::new();
        app.insert_resource(NotificationEnvConfig { disabled: true })
            .add_plugins(NotificationPlugin::with_prefix("studio"));
        assert!(
            app.world_mut()
                .query::<&NotificationConfig>()
                .single(app.world())
                .expect("single NotificationConfig")
                .disabled
        );

        let mut enabled_app = App::new();
        enabled_app
            .insert_resource(NotificationEnvConfig { disabled: false })
            .add_plugins(NotificationPlugin::with_prefix("studio"));
        assert!(
            !enabled_app
                .world_mut()
                .query::<&NotificationConfig>()
                .single(enabled_app.world())
                .expect("single NotificationConfig")
                .disabled
        );
    }
}
