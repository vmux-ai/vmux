use bevy_app::{App, Plugin, Startup, Update};
use bevy_ecs::message::{MessageReader, Messages};
use bevy_ecs::name::Name;
use bevy_ecs::schedule::IntoScheduleConfigs;
use bevy_ecs::system::Commands;
use vmux_sdk::deeplink::{
    ArgvReceived, DeepLinkOpened, DeepLinkPlugin, DeepLinkReceived, DeepLinkRejected, DeepLinkSet,
    DeepLinkSource, FileAssociation, FileAssociationSpec, LinuxDesktopMimeTypes, MacosPlistEntry,
    MessageSender, SchemeRole, UrlScheme, WindowsRegistryManifest,
};

fn main() {
    let mut app = App::new();
    app.add_plugins((DeepLinkPlugin::default(), DeepLinkExamplePlugin));
    app.update();

    let sender = app
        .world()
        .resource::<MessageSender<DeepLinkReceived>>()
        .clone();
    let _ = sender.send(DeepLinkReceived {
        raw: "myapp://open/doc?id=42".to_string(),
        source: DeepLinkSource::SingleInstanceIpc,
    });
    let _ = sender.send(DeepLinkReceived {
        raw: "unknown://ignored".to_string(),
        source: DeepLinkSource::OsLaunch,
    });
    app.world_mut()
        .resource_mut::<Messages<ArgvReceived>>()
        .write(ArgvReceived(vec![
            "myapp".to_string(),
            "/workspace/README.md".to_string(),
        ]));
    app.update();

    let schemes = [UrlScheme::try_from(("myapp", SchemeRole::Editor)).expect("valid scheme")];
    let associations = [FileAssociation::try_from(FileAssociationSpec {
        extensions: vec!["md".to_string(), "ron".to_string()],
        mime_types: vec!["text/markdown".to_string()],
        uti: Some("net.daringfireball.markdown".to_string()),
        description: "Markdown Document".to_string(),
    })
    .expect("valid association")];

    println!(
        "macOS Info.plist fragment:\n{}",
        MacosPlistEntry::render_fragments(&schemes, &associations)
    );
    println!(
        "Linux .desktop line:\n{}",
        LinuxDesktopMimeTypes::render(&schemes, &associations)
    );
    let registry = WindowsRegistryManifest::render(
        "MyApp",
        r"C:\Program Files\MyApp\myapp.exe",
        &schemes,
        &associations,
    );
    println!("Windows registry entries: {}", registry.entries.len());
}

struct DeepLinkExamplePlugin;

impl Plugin for DeepLinkExamplePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, register_handlers)
            .add_systems(Update, (log_opened, log_rejected).after(DeepLinkSet::Route));
    }
}

fn register_handlers(mut commands: Commands) {
    if let Ok(scheme) = UrlScheme::try_from(("myapp", SchemeRole::Editor)) {
        commands.spawn((Name::new("MyApp URL scheme"), scheme));
    }
    if let Ok(assoc) = FileAssociation::try_from(FileAssociationSpec {
        extensions: vec!["md".to_string(), "ron".to_string()],
        mime_types: vec!["text/markdown".to_string()],
        uti: Some("net.daringfireball.markdown".to_string()),
        description: "Markdown Document".to_string(),
    }) {
        commands.spawn((Name::new("Document association"), assoc));
    }
}

fn log_opened(mut opened: MessageReader<DeepLinkOpened>) {
    for event in opened.read() {
        println!(
            "OPENED via {:?} (entity {:?}): {:?}",
            event.source, event.matched_entity, event.target
        );
    }
}

fn log_rejected(mut rejected: MessageReader<DeepLinkRejected>) {
    for event in rejected.read() {
        println!("REJECTED {:?}: {}", event.raw, event.error);
    }
}
