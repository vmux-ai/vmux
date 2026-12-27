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
