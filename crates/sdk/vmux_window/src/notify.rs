use bevy_app::{App, Plugin, Startup, Update};
use bevy_ecs::prelude::{Commands, Component, MessageReader, Name, Res, Resource, Single};
use vmux_ecs::notify::OsNotify;

#[cfg(target_os = "macos")]
use crate::driver::notify::NativeNotifier;

#[derive(Resource, Clone, Debug)]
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
        let mut config = self.config.clone();
        if [
            "VMUX_DISABLE_NOTIFICATIONS",
            "VMUX_TEST",
            "VMUX_DEMO_ISOLATED",
        ]
        .iter()
        .any(|key| std::env::var(key).is_ok_and(|v| v == "1" || v.eq_ignore_ascii_case("true")))
        {
            config.disabled = true;
        }
        app.insert_resource(config)
            .add_message::<OsNotify>()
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

fn request_notification_auth(config: Res<NotificationConfig>) {
    #[cfg(target_os = "macos")]
    if !config.disabled {
        NativeNotifier::request_auth();
    }
    #[cfg(not(target_os = "macos"))]
    let _ = &config;
}

fn post_os_notifications(
    mut reader: MessageReader<OsNotify>,
    mut sequence: Single<&mut NotificationSequence>,
    config: Res<NotificationConfig>,
) {
    if config.disabled {
        reader.clear();
        return;
    }
    #[cfg(target_os = "macos")]
    {
        let events: Vec<OsNotify> = reader.read().cloned().collect();
        if events.is_empty() {
            return;
        }
        NativeNotifier::post(&events, || {
            let seq = sequence.0;
            sequence.0 = sequence.0.wrapping_add(1);
            format!("{}-{seq}", config.identifier_prefix)
        });
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = &config;
        for _ in reader.read() {
            sequence.0 = sequence.0.wrapping_add(1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plugin_spawns_sequence_with_configured_prefix() {
        let mut app = App::new();
        app.add_plugins(NotificationPlugin::with_prefix("studio"));
        app.update();

        let config = app.world().resource::<NotificationConfig>();
        assert_eq!(config.identifier_prefix, "studio");
        assert_eq!(
            app.world_mut()
                .query::<&NotificationSequence>()
                .iter(app.world())
                .count(),
            1
        );
    }
}
