use std::env;

use bevy_app::{App, Plugin, Startup, Update};
use bevy_ecs::message::{MessageReader, MessageWriter};
use bevy_ecs::schedule::IntoScheduleConfigs;

use crate::DeepLinkSet;
use crate::model::{ArgvReceived, DeepLinkReceived, DeepLinkSource};

pub(crate) struct PlatformDeepLinkPlugin {
    pub(crate) read_startup_argv: bool,
}

impl Plugin for PlatformDeepLinkPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, parse_argv.in_set(DeepLinkSet::Ingest));
        if self.read_startup_argv {
            app.add_systems(Startup, read_process_argv);
        }
    }
}

fn read_process_argv(mut argv: MessageWriter<ArgvReceived>) {
    argv.write(ArgvReceived(env::args().collect()));
}

fn parse_argv(
    mut incoming: MessageReader<ArgvReceived>,
    mut received: MessageWriter<DeepLinkReceived>,
) {
    for batch in incoming.read() {
        let mut literal = false;
        for arg in batch.0.iter().skip(1) {
            let trimmed = arg.trim();
            if trimmed.is_empty() {
                continue;
            }
            if literal {
                received.write(DeepLinkReceived {
                    raw: trimmed.to_string(),
                    source: DeepLinkSource::CliArgv,
                });
                continue;
            }
            if trimmed == "--" {
                literal = true;
                continue;
            }
            if trimmed.starts_with('-')
                || (trimmed.starts_with('/') && !trimmed.contains(':') && !trimmed.contains('\\'))
            {
                continue;
            }
            let unquoted = trimmed
                .strip_prefix('"')
                .and_then(|value| value.strip_suffix('"'))
                .unwrap_or(trimmed);
            if !unquoted.is_empty() {
                received.write(DeepLinkReceived {
                    raw: unquoted.to_string(),
                    source: DeepLinkSource::CliArgv,
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use bevy_app::{App, Update};
    use bevy_ecs::message::{MessageReader, Messages};
    use bevy_ecs::resource::Resource;
    use bevy_ecs::schedule::IntoScheduleConfigs;
    use bevy_ecs::system::ResMut;

    use super::*;

    #[derive(Resource, Default)]
    struct Captured(Vec<DeepLinkReceived>);

    fn capture(mut reader: MessageReader<DeepLinkReceived>, mut out: ResMut<Captured>) {
        out.0.extend(reader.read().cloned());
    }

    #[test]
    fn windows_parse_argv_skips_slash_flags_and_unquotes_links() {
        let mut app = App::new();
        app.init_resource::<Captured>()
            .add_message::<ArgvReceived>()
            .add_message::<DeepLinkReceived>()
            .add_plugins(PlatformDeepLinkPlugin {
                read_startup_argv: false,
            })
            .add_systems(Update, capture.after(DeepLinkSet::Ingest));
        app.world_mut()
            .resource_mut::<Messages<ArgvReceived>>()
            .write(ArgvReceived(vec![
                "myapp.exe".to_string(),
                "/minimized".to_string(),
                "\"myapp://open/doc\"".to_string(),
                r"C:\docs\readme.md".to_string(),
            ]));
        app.update();

        let captured = &app.world().resource::<Captured>().0;
        assert_eq!(captured.len(), 2);
        assert_eq!(captured[0].raw, "myapp://open/doc");
        assert_eq!(captured[1].raw, r"C:\docs\readme.md");
    }
}
