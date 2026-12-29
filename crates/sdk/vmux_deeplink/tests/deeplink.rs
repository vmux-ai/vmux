use std::path::PathBuf;

use bevy_app::{App, Plugin, Startup, Update};
use bevy_ecs::entity::Entity;
use bevy_ecs::message::{MessageReader, Messages};
use bevy_ecs::name::Name;
use bevy_ecs::resource::Resource;
use bevy_ecs::schedule::IntoScheduleConfigs;
use bevy_ecs::system::{Commands, ResMut};
use vmux_deeplink::{
    ArgvReceived, ChannelSender, DeepLinkError, DeepLinkOpened, DeepLinkPlugin, DeepLinkReceived,
    DeepLinkRejected, DeepLinkSet, DeepLinkSource, DeepLinkTarget, FileAssociation,
    FileAssociationSpec, LinuxDesktopMimeTypes, MacosPlistEntry, MessageSender, SchemeRole,
    UrlScheme, WindowsRegistryEntry, WindowsRegistryManifest,
};

#[derive(Resource, Default)]
struct RecordedDeepLinks {
    opened: Vec<DeepLinkOpened>,
    rejected: Vec<DeepLinkRejected>,
}

fn record_events(
    mut opened: MessageReader<DeepLinkOpened>,
    mut rejected: MessageReader<DeepLinkRejected>,
    mut log: ResMut<RecordedDeepLinks>,
) {
    log.opened.extend(opened.read().cloned());
    log.rejected.extend(rejected.read().cloned());
}

fn test_app() -> App {
    let mut app = App::new();
    app.init_resource::<RecordedDeepLinks>()
        .add_plugins(DeepLinkPlugin::default())
        .add_systems(Update, record_events.after(DeepLinkSet::Route));
    app
}

#[test]
fn url_scheme_validates_rfc_3986_and_normalizes_lowercase() {
    let valid = UrlScheme::try_from("MyApp+Dev-1.0").expect("valid RFC 3986 scheme");
    assert_eq!(valid.scheme, "myapp+dev-1.0");
    assert_eq!(valid.role, SchemeRole::Editor);

    let viewer = UrlScheme::try_from(("VMUX", SchemeRole::Viewer)).expect("valid viewer scheme");
    assert_eq!(viewer.scheme, "vmux");
    assert_eq!(viewer.role, SchemeRole::Viewer);

    for invalid in ["", "1app", "+app", "my_app", "my app", "my:app", "my/app"] {
        assert_eq!(
            UrlScheme::try_from(invalid),
            Err(DeepLinkError::InvalidScheme),
            "expected invalid scheme for {invalid:?}"
        );
    }
}

#[test]
fn matching_url_emits_deep_link_opened_with_parsed_components_and_entity() {
    let mut app = test_app();
    let scheme_entity = app
        .world_mut()
        .spawn((
            Name::new("MyApp URL scheme"),
            UrlScheme::try_from("MyApp").expect("valid scheme"),
        ))
        .id();

    app.world_mut()
        .resource_mut::<Messages<DeepLinkReceived>>()
        .write(DeepLinkReceived {
            raw: "MYAPP://open/doc?id=42&mode=edit".to_string(),
            source: DeepLinkSource::OsLaunch,
        });
    app.update();

    let log = app.world().resource::<RecordedDeepLinks>();
    assert!(log.rejected.is_empty());
    assert_eq!(log.opened.len(), 1);
    assert_eq!(log.opened[0].matched_entity, scheme_entity);
    assert_eq!(log.opened[0].source, DeepLinkSource::OsLaunch);
    assert_eq!(
        log.opened[0].target,
        DeepLinkTarget::Url {
            scheme: "myapp".to_string(),
            raw: "MYAPP://open/doc?id=42&mode=edit".to_string(),
            host: Some("open".to_string()),
            path: "/doc".to_string(),
            query_pairs: vec![
                ("id".to_string(), "42".to_string()),
                ("mode".to_string(), "edit".to_string()),
            ],
        }
    );
}

#[test]
fn unregistered_scheme_and_malformed_links_emit_deep_link_rejected() {
    let mut app = test_app();
    app.world_mut()
        .spawn(UrlScheme::try_from("myapp").expect("valid scheme"));

    {
        let mut inbox = app.world_mut().resource_mut::<Messages<DeepLinkReceived>>();
        inbox.write(DeepLinkReceived {
            raw: "otherapp://open/item".to_string(),
            source: DeepLinkSource::CliArgv,
        });
        inbox.write(DeepLinkReceived {
            raw: "123invalid://open".to_string(),
            source: DeepLinkSource::CliArgv,
        });
        inbox.write(DeepLinkReceived {
            raw: "   ".to_string(),
            source: DeepLinkSource::CliArgv,
        });
    }
    app.update();

    let log = app.world().resource::<RecordedDeepLinks>();
    assert!(log.opened.is_empty());
    assert_eq!(log.rejected.len(), 3);
    assert_eq!(
        log.rejected[0].error,
        DeepLinkError::UnregisteredScheme("otherapp".to_string())
    );
    assert_eq!(log.rejected[1].error, DeepLinkError::InvalidScheme);
    assert!(matches!(
        log.rejected[2].error,
        DeepLinkError::ParseFailed(_)
    ));
}

#[test]
fn file_association_matches_extensions_case_insensitively_and_rejects_unknown() {
    let mut app = test_app();
    let docs_entity = app
        .world_mut()
        .spawn(
            FileAssociation::try_from(FileAssociationSpec {
                extensions: vec![".MD".to_string(), "ron".to_string()],
                mime_types: vec!["text/markdown".to_string()],
                uti: Some("net.daringfireball.markdown".to_string()),
                description: "Markdown or RON document".to_string(),
            })
            .expect("valid association"),
        )
        .id();

    {
        let mut inbox = app.world_mut().resource_mut::<Messages<DeepLinkReceived>>();
        inbox.write(DeepLinkReceived {
            raw: "/workspace/README.MD".to_string(),
            source: DeepLinkSource::CliArgv,
        });
        inbox.write(DeepLinkReceived {
            raw: "C:\\workspace\\feature.RON".to_string(),
            source: DeepLinkSource::OsLaunch,
        });
        inbox.write(DeepLinkReceived {
            raw: "file:///tmp/demo.md".to_string(),
            source: DeepLinkSource::SingleInstanceIpc,
        });
        inbox.write(DeepLinkReceived {
            raw: "/workspace/archive.zip".to_string(),
            source: DeepLinkSource::CliArgv,
        });
    }
    app.update();

    let log = app.world().resource::<RecordedDeepLinks>();
    assert_eq!(log.opened.len(), 3);
    assert_eq!(log.opened[0].matched_entity, docs_entity);
    assert_eq!(
        log.opened[0].target,
        DeepLinkTarget::FilePath(PathBuf::from("/workspace/README.MD"))
    );
    assert_eq!(log.opened[1].matched_entity, docs_entity);
    assert_eq!(
        log.opened[1].target,
        DeepLinkTarget::FilePath(PathBuf::from("C:\\workspace\\feature.RON"))
    );
    assert_eq!(log.opened[2].matched_entity, docs_entity);
    assert_eq!(log.opened[2].source, DeepLinkSource::SingleInstanceIpc);
    assert_eq!(log.rejected.len(), 1);
    assert_eq!(
        log.rejected[0].error,
        DeepLinkError::UnsupportedExtension("zip".to_string())
    );
}

#[test]
fn multiple_plugins_independently_spawn_schemes_and_associations_without_conflicts() {
    #[derive(Resource, Default)]
    struct PluginEntities {
        alpha_scheme: Option<Entity>,
        beta_scheme: Option<Entity>,
        beta_assoc: Option<Entity>,
    }

    struct AlphaPlugin;

    impl Plugin for AlphaPlugin {
        fn build(&self, app: &mut App) {
            app.add_systems(
                Startup,
                |mut commands: Commands, mut entities: ResMut<PluginEntities>| {
                    let entity = commands
                        .spawn(UrlScheme::try_from("alpha").expect("alpha scheme"))
                        .id();
                    entities.alpha_scheme = Some(entity);
                },
            );
        }
    }

    struct BetaPlugin;

    impl Plugin for BetaPlugin {
        fn build(&self, app: &mut App) {
            app.add_systems(
                Startup,
                |mut commands: Commands, mut entities: ResMut<PluginEntities>| {
                    let scheme_entity = commands
                        .spawn(UrlScheme::try_from("beta").expect("beta scheme"))
                        .id();
                    let assoc_entity = commands
                        .spawn(FileAssociation::try_from("ron").expect("ron assoc"))
                        .id();
                    entities.beta_scheme = Some(scheme_entity);
                    entities.beta_assoc = Some(assoc_entity);
                },
            );
        }
    }

    let mut app = test_app();
    app.init_resource::<PluginEntities>()
        .add_plugins((AlphaPlugin, BetaPlugin));
    app.update();

    let (alpha_entity, beta_entity, assoc_entity) = {
        let entities = app.world().resource::<PluginEntities>();
        (
            entities.alpha_scheme.expect("alpha entity"),
            entities.beta_scheme.expect("beta entity"),
            entities.beta_assoc.expect("assoc entity"),
        )
    };

    {
        let mut inbox = app.world_mut().resource_mut::<Messages<DeepLinkReceived>>();
        inbox.write(DeepLinkReceived {
            raw: "alpha://ping".to_string(),
            source: DeepLinkSource::OsLaunch,
        });
        inbox.write(DeepLinkReceived {
            raw: "beta://pong".to_string(),
            source: DeepLinkSource::OsLaunch,
        });
        inbox.write(DeepLinkReceived {
            raw: "/tmp/config.ron".to_string(),
            source: DeepLinkSource::CliArgv,
        });
    }
    app.update();

    let log = app.world().resource::<RecordedDeepLinks>();
    assert!(log.rejected.is_empty());
    assert_eq!(log.opened.len(), 3);
    assert_eq!(log.opened[0].matched_entity, alpha_entity);
    assert_eq!(log.opened[1].matched_entity, beta_entity);
    assert_eq!(log.opened[2].matched_entity, assoc_entity);
}

#[test]
fn channel_and_single_instance_message_sender_handoff_routes_into_deep_link_opened() {
    let mut app = test_app();
    let scheme_entity = app
        .world_mut()
        .spawn(UrlScheme::try_from("vmux").expect("vmux scheme"))
        .id();

    let (entity_tx, entity_rx) = ChannelSender::<DeepLinkReceived>::unbounded();
    app.world_mut()
        .spawn((Name::new("Single-instance IPC listener"), entity_rx));

    let global_tx = app
        .world()
        .resource::<MessageSender<DeepLinkReceived>>()
        .clone();

    global_tx
        .send(DeepLinkReceived {
            raw: "vmux://workspace/open?pane=1".to_string(),
            source: DeepLinkSource::SingleInstanceIpc,
        })
        .expect("global message handoff");
    entity_tx
        .send(DeepLinkReceived {
            raw: "vmux://workspace/focus?pane=2".to_string(),
            source: DeepLinkSource::OsLaunch,
        })
        .expect("entity channel handoff");

    app.update();

    let log = app.world().resource::<RecordedDeepLinks>();
    assert!(log.rejected.is_empty());
    assert_eq!(log.opened.len(), 2);
    assert!(
        log.opened
            .iter()
            .all(|item| item.matched_entity == scheme_entity)
    );
    assert!(
        log.opened
            .iter()
            .any(|item| item.source == DeepLinkSource::SingleInstanceIpc)
    );
    assert!(
        log.opened
            .iter()
            .any(|item| item.source == DeepLinkSource::OsLaunch)
    );
}

#[test]
fn argv_received_message_filters_os_flags_and_routes_through_ecs() {
    let mut app = test_app();
    let scheme_entity = app
        .world_mut()
        .spawn(UrlScheme::try_from("myapp").expect("myapp scheme"))
        .id();
    let assoc_entity = app
        .world_mut()
        .spawn(FileAssociation::try_from("md").expect("md assoc"))
        .id();

    app.world_mut()
        .resource_mut::<Messages<ArgvReceived>>()
        .write(ArgvReceived(vec![
            "/Applications/MyApp.app/Contents/MacOS/myapp".to_string(),
            "--profile".to_string(),
            "-psn_0_12345".to_string(),
            "myapp://open/doc?id=7".to_string(),
            "--".to_string(),
            "-leading-dash.md".to_string(),
            "unknown://nope".to_string(),
        ]));
    app.update();

    let log = app.world().resource::<RecordedDeepLinks>();
    assert_eq!(log.opened.len(), 2);
    assert_eq!(log.opened[0].matched_entity, scheme_entity);
    assert_eq!(log.opened[0].source, DeepLinkSource::CliArgv);
    assert_eq!(
        log.opened[0].target,
        DeepLinkTarget::Url {
            scheme: "myapp".to_string(),
            raw: "myapp://open/doc?id=7".to_string(),
            host: Some("open".to_string()),
            path: "/doc".to_string(),
            query_pairs: vec![("id".to_string(), "7".to_string())],
        }
    );
    assert_eq!(log.opened[1].matched_entity, assoc_entity);
    assert_eq!(log.opened[1].source, DeepLinkSource::CliArgv);
    assert_eq!(
        log.opened[1].target,
        DeepLinkTarget::FilePath(PathBuf::from("-leading-dash.md"))
    );
    assert_eq!(log.rejected.len(), 1);
    assert_eq!(
        log.rejected[0].error,
        DeepLinkError::UnregisteredScheme("unknown".to_string())
    );
}

#[test]
fn startup_argv_plugin_option_composes_cleanly() {
    let mut app = App::new();
    app.add_plugins(DeepLinkPlugin {
        read_startup_argv: true,
    });
    app.update();
    assert!(app.is_plugin_added::<DeepLinkPlugin>());
}

#[test]
fn manifest_builders_produce_deterministic_macos_linux_and_windows_outputs() {
    let schemes = vec![
        UrlScheme::try_from(("MyApp", SchemeRole::Editor)).expect("myapp scheme"),
        UrlScheme::try_from(("myapp-view", SchemeRole::Viewer)).expect("viewer scheme"),
    ];
    let associations = vec![
        FileAssociation::try_from(FileAssociationSpec {
            extensions: vec!["md".to_string(), "ron".to_string()],
            mime_types: vec!["text/markdown".to_string(), "application/ron".to_string()],
            uti: Some("ai.vmux.document".to_string()),
            description: "MyApp & Notes".to_string(),
        })
        .expect("valid association"),
    ];

    let plist = MacosPlistEntry::from((schemes.as_slice(), associations.as_slice()));
    let expected_plist = concat!(
        "<key>CFBundleURLTypes</key>\n",
        "<array>\n",
        "\t<dict>\n",
        "\t\t<key>CFBundleTypeRole</key>\n",
        "\t\t<string>Editor</string>\n",
        "\t\t<key>CFBundleURLName</key>\n",
        "\t\t<string>myapp</string>\n",
        "\t\t<key>CFBundleURLSchemes</key>\n",
        "\t\t<array>\n",
        "\t\t\t<string>myapp</string>\n",
        "\t\t</array>\n",
        "\t</dict>\n",
        "\t<dict>\n",
        "\t\t<key>CFBundleTypeRole</key>\n",
        "\t\t<string>Viewer</string>\n",
        "\t\t<key>CFBundleURLName</key>\n",
        "\t\t<string>myapp-view</string>\n",
        "\t\t<key>CFBundleURLSchemes</key>\n",
        "\t\t<array>\n",
        "\t\t\t<string>myapp-view</string>\n",
        "\t\t</array>\n",
        "\t</dict>\n",
        "</array>\n",
        "<key>CFBundleDocumentTypes</key>\n",
        "<array>\n",
        "\t<dict>\n",
        "\t\t<key>CFBundleTypeName</key>\n",
        "\t\t<string>MyApp &amp; Notes</string>\n",
        "\t\t<key>CFBundleTypeRole</key>\n",
        "\t\t<string>Editor</string>\n",
        "\t\t<key>CFBundleTypeExtensions</key>\n",
        "\t\t<array>\n",
        "\t\t\t<string>md</string>\n",
        "\t\t\t<string>ron</string>\n",
        "\t\t</array>\n",
        "\t\t<key>LSItemContentTypes</key>\n",
        "\t\t<array>\n",
        "\t\t\t<string>ai.vmux.document</string>\n",
        "\t\t</array>\n",
        "\t\t<key>CFBundleTypeMIMETypes</key>\n",
        "\t\t<array>\n",
        "\t\t\t<string>text/markdown</string>\n",
        "\t\t\t<string>application/ron</string>\n",
        "\t\t</array>\n",
        "\t</dict>\n",
        "</array>\n",
    );
    assert_eq!(plist.xml, expected_plist);
    assert_eq!(plist.url_schemes, vec!["myapp", "myapp-view"]);
    assert_eq!(plist.document_extensions, vec!["md", "ron"]);

    let desktop = LinuxDesktopMimeTypes::from((schemes.as_slice(), associations.as_slice()));
    assert_eq!(
        desktop.line,
        "MimeType=x-scheme-handler/myapp;x-scheme-handler/myapp-view;text/markdown;application/ron;"
    );

    let registry = WindowsRegistryManifest::from((
        "MyApp",
        r"C:\Program Files\MyApp\myapp.exe",
        &schemes[..1],
        associations.as_slice(),
    ));
    assert_eq!(
        registry.entries,
        vec![
            WindowsRegistryEntry {
                key_path: r"HKCU\Software\Classes\myapp".to_string(),
                value_name: String::new(),
                value_data: "URL:myapp Protocol".to_string(),
            },
            WindowsRegistryEntry {
                key_path: r"HKCU\Software\Classes\myapp".to_string(),
                value_name: "URL Protocol".to_string(),
                value_data: String::new(),
            },
            WindowsRegistryEntry {
                key_path: r"HKCU\Software\Classes\myapp\shell\open\command".to_string(),
                value_name: String::new(),
                value_data: "\"C:\\Program Files\\MyApp\\myapp.exe\" \"%1\"".to_string(),
            },
            WindowsRegistryEntry {
                key_path: r"HKCU\Software\Classes\.md".to_string(),
                value_name: String::new(),
                value_data: "MyApp.md".to_string(),
            },
            WindowsRegistryEntry {
                key_path: r"HKCU\Software\Classes\MyApp.md".to_string(),
                value_name: String::new(),
                value_data: "MyApp & Notes".to_string(),
            },
            WindowsRegistryEntry {
                key_path: r"HKCU\Software\Classes\MyApp.md\shell\open\command".to_string(),
                value_name: String::new(),
                value_data: "\"C:\\Program Files\\MyApp\\myapp.exe\" \"%1\"".to_string(),
            },
            WindowsRegistryEntry {
                key_path: r"HKCU\Software\Classes\.ron".to_string(),
                value_name: String::new(),
                value_data: "MyApp.ron".to_string(),
            },
            WindowsRegistryEntry {
                key_path: r"HKCU\Software\Classes\MyApp.ron".to_string(),
                value_name: String::new(),
                value_data: "MyApp & Notes".to_string(),
            },
            WindowsRegistryEntry {
                key_path: r"HKCU\Software\Classes\MyApp.ron\shell\open\command".to_string(),
                value_name: String::new(),
                value_data: "\"C:\\Program Files\\MyApp\\myapp.exe\" \"%1\"".to_string(),
            },
        ]
    );
}
