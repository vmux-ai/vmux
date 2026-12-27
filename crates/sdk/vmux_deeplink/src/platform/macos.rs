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
        let mut skip_next = false;
        for arg in batch.0.iter().skip(1) {
            if skip_next {
                skip_next = false;
                continue;
            }
            if literal {
                if !arg.trim().is_empty() {
                    received.write(DeepLinkReceived {
                        raw: arg.clone(),
                        source: DeepLinkSource::CliArgv,
                    });
                }
                continue;
            }
            if arg == "--" {
                literal = true;
                continue;
            }
            if arg.starts_with("-psn_") {
                continue;
            }
            if arg == "-NSDocumentRevisionsDebugMode" {
                skip_next = true;
                continue;
            }
            if arg.starts_with('-') {
                continue;
            }
            if !arg.trim().is_empty() {
                received.write(DeepLinkReceived {
                    raw: arg.clone(),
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
    fn macos_parse_argv_skips_launch_services_and_revisions_flags() {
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
                "MyApp".to_string(),
                "-psn_0_999".to_string(),
                "-NSDocumentRevisionsDebugMode".to_string(),
                "YES".to_string(),
                "myapp://open".to_string(),
            ]));
        app.update();

        let captured = &app.world().resource::<Captured>().0;
        assert_eq!(captured.len(), 1);
        assert_eq!(captured[0].raw, "myapp://open");
    }
}
