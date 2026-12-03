use bevy_app::{App, Plugin, Startup, Update};
use bevy_ecs::prelude::{Commands, Component, MessageReader, Name, Res, Resource, Single};
use vmux_ecs::notify::OsNotify;

#[cfg(target_os = "macos")]
use crate::driver::notify::NativeNotifier;

#[derive(Resource, Clone, Debug)]
pub struct NotificationConfig {
    pub identifier_prefix: String,
}

impl Default for NotificationConfig {
    fn default() -> Self {
        Self {
            identifier_prefix: String::from("vmux"),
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
            },
        }
    }
}

impl Plugin for NotificationPlugin {
    fn build(&self, app: &mut App) {
        app.insert_resource(self.config.clone())
            .add_message::<OsNotify>()
            .add_systems(Startup, (spawn_sequence, request_notification_auth))
            .add_systems(Update, post_os_notifications);
    }
}

#[derive(Component, Default)]
struct NotificationSequence(u64);

impl NotificationSequence {
    fn next_id(&mut self, prefix: &str) -> String {
        let seq = self.0;
        self.0 = self.0.wrapping_add(1);
        format!("{prefix}-{seq}")
    }
}

fn spawn_sequence(mut commands: Commands) {
    commands.spawn((
        Name::new("OS notification sequence"),
        NotificationSequence::default(),
    ));
}

fn request_notification_auth() {
    #[cfg(target_os = "macos")]
    NativeNotifier::request_auth();
}

fn post_os_notifications(
    mut reader: MessageReader<OsNotify>,
    mut sequence: Single<&mut NotificationSequence>,
    config: Res<NotificationConfig>,
) {
    #[cfg(target_os = "macos")]
    {
        let events: Vec<OsNotify> = reader.read().cloned().collect();
        if events.is_empty() {
            return;
        }
        NativeNotifier::post(&events, || sequence.next_id(&config.identifier_prefix));
    }
    #[cfg(not(target_os = "macos"))]
    {
        for _ in reader.read() {
            let _ = sequence.next_id(&config.identifier_prefix);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sequence_generates_prefixed_monotonic_identifiers() {
        let mut sequence = NotificationSequence::default();
        assert_eq!(sequence.next_id("demo"), "demo-0");
        assert_eq!(sequence.next_id("demo"), "demo-1");
    }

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
