use bevy_app::{App, Plugin, Update};
use bevy_ecs::entity::Entity;
use bevy_ecs::message::{MessageReader, MessageWriter};
use bevy_ecs::observer::On;
use bevy_ecs::schedule::IntoScheduleConfigs;
use bevy_ecs::system::Query;
use vmux_ecs::channel::{AsyncChannelPlugin, ChannelReceived};
use vmux_ecs::system_set;

pub use manifest::{
    LinuxDesktopMimeTypes, MacosPlistEntry, WindowsRegistryEntry, WindowsRegistryManifest,
};
pub use model::{
    ArgvReceived, DeepLinkError, DeepLinkOpened, DeepLinkReceived, DeepLinkRejected,
    DeepLinkSource, DeepLinkTarget, FileAssociation, FileAssociationSpec, SchemeRole, UrlScheme,
};
pub use vmux_ecs::channel::{AsyncChannel, ChannelSender, MessageSender};

mod manifest;
mod model;
mod platform;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DeepLinkPlugin {
    pub read_startup_argv: bool,
}

impl Plugin for DeepLinkPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            AsyncChannelPlugin::<DeepLinkReceived>::default(),
            AsyncChannelPlugin::message::<DeepLinkReceived>(),
            platform::PlatformDeepLinkPlugin {
                read_startup_argv: self.read_startup_argv,
            },
        ))
        .add_message::<ArgvReceived>()
        .add_message::<DeepLinkReceived>()
        .add_message::<DeepLinkOpened>()
        .add_message::<DeepLinkRejected>()
        .configure_sets(Update, (DeepLinkSet::Ingest, DeepLinkSet::Route).chain())
        .add_observer(on_channel_received)
        .add_systems(Update, route.in_set(DeepLinkSet::Route));
    }
}

#[system_set]
pub enum DeepLinkSet {
    Ingest,
    Route,
}

fn on_channel_received(
    mut trigger: On<ChannelReceived<DeepLinkReceived>>,
    mut received: MessageWriter<DeepLinkReceived>,
) {
    if let Some(item) = trigger.event_mut().item.take() {
        received.write(item);
    }
}

fn route(
    mut incoming: MessageReader<DeepLinkReceived>,
    schemes: Query<(Entity, &UrlScheme)>,
    associations: Query<(Entity, &FileAssociation)>,
    mut opened: MessageWriter<DeepLinkOpened>,
    mut rejected: MessageWriter<DeepLinkRejected>,
) {
    for message in incoming.read() {
        let target = match DeepLinkTarget::try_from(message.raw.as_str()) {
            Ok(target) => target,
            Err(error) => {
                tracing::warn!(raw = %message.raw, %error, "rejected malformed deep link");
                rejected.write(DeepLinkRejected {
                    raw: message.raw.clone(),
                    error,
                });
                continue;
            }
        };
        match &target {
            DeepLinkTarget::Url { scheme, .. } => {
                let matched = schemes
                    .iter()
                    .find(|(_, entry)| entry.scheme.eq_ignore_ascii_case(scheme));
                if let Some((matched_entity, _)) = matched {
                    tracing::debug!(scheme = %scheme, ?matched_entity, "opened URL deep link");
                    opened.write(DeepLinkOpened {
                        target,
                        matched_entity,
                        source: message.source,
                    });
                } else {
                    tracing::warn!(scheme = %scheme, "rejected unregistered URL scheme");
                    rejected.write(DeepLinkRejected {
                        raw: message.raw.clone(),
                        error: DeepLinkError::UnregisteredScheme(scheme.clone()),
                    });
                }
            }
            DeepLinkTarget::FilePath(path) => {
                let extension = path
                    .extension()
                    .and_then(|ext| ext.to_str())
                    .map(str::to_ascii_lowercase);
                let Some(ext) = extension.filter(|value| !value.is_empty()) else {
                    tracing::warn!(path = %path.display(), "rejected file path without extension");
                    rejected.write(DeepLinkRejected {
                        raw: message.raw.clone(),
                        error: DeepLinkError::UnsupportedExtension(String::new()),
                    });
                    continue;
                };
                let matched = associations.iter().find(|(_, entry)| {
                    entry.extensions.iter().any(|candidate| {
                        candidate
                            .trim()
                            .trim_start_matches('.')
                            .eq_ignore_ascii_case(&ext)
                    })
                });
                if let Some((matched_entity, _)) = matched {
                    tracing::debug!(extension = %ext, ?matched_entity, "opened file association deep link");
                    opened.write(DeepLinkOpened {
                        target,
                        matched_entity,
                        source: message.source,
                    });
                } else {
                    tracing::warn!(extension = %ext, "rejected unsupported file extension");
                    rejected.write(DeepLinkRejected {
                        raw: message.raw.clone(),
                        error: DeepLinkError::UnsupportedExtension(ext),
                    });
                }
            }
        }
    }
}
