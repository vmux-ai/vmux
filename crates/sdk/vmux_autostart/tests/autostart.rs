use std::fs;
use std::path::PathBuf;

use bevy_app::{App, Update};
use bevy_ecs::message::{MessageCursor, MessageReader, Messages};
use bevy_ecs::resource::Resource;
use bevy_ecs::system::ResMut;
use vmux_autostart::{
    AutostartBackend, AutostartBackendKind, AutostartChanged, AutostartConfig, AutostartEnvConfig,
    AutostartError, AutostartPlugin, AutostartState, AutostartStatus, CodecError, DesktopEntry,
    DesktopFileName, DisableAutostartRequest, EnableAutostartRequest, LaunchAgentFileName,
    LaunchAgentPlist, QueryAutostartRequest, SecondInstanceArgsReceived, WindowsRunEntry,
};

#[derive(Resource, Default)]
struct RecordedSecondInstances(Vec<SecondInstanceArgsReceived>);

fn capture_second_instances(
    mut reader: MessageReader<SecondInstanceArgsReceived>,
    mut recorded: ResMut<RecordedSecondInstances>,
) {
    for message in reader.read() {
        recorded.0.push(message.clone());
    }
}

fn sample_config() -> AutostartConfig {
    AutostartConfig {
        app_id: "ai.vmux.desktop".to_string(),
        display_name: "Vmux Desktop".to_string(),
        executable: PathBuf::from("/Applications/Vmux.app/Contents/MacOS/vmux_desktop"),
        args: vec!["--profile".to_string(), "personal".to_string()],
        hidden: false,
    }
}

fn drain_changed(app: &App, cursor: &mut MessageCursor<AutostartChanged>) -> Vec<AutostartChanged> {
    let messages = app.world().resource::<Messages<AutostartChanged>>();
    cursor.read(messages).cloned().collect()
}

#[test]
fn memory_backend_handles_query_enable_disable_and_error_flows() {
    let mut app = App::new();
    app.add_plugins(AutostartPlugin)
        .insert_resource(sample_config())
        .insert_resource(AutostartBackend {
            kind: AutostartBackendKind::Memory,
            root: None,
            memory_state: AutostartState::Disabled,
            forced_error: None,
        });
    let mut cursor = MessageCursor::default();

    app.world_mut().write_message(QueryAutostartRequest);
    app.update();
    assert_eq!(
        app.world().resource::<AutostartStatus>(),
        &AutostartStatus {
            state: AutostartState::Disabled,
            last_error: None,
        }
    );
    assert_eq!(
        drain_changed(&app, &mut cursor),
        vec![AutostartChanged {
            state: AutostartState::Disabled,
            error: None,
        }]
    );

    app.world_mut().write_message(EnableAutostartRequest);
    app.update();
    assert_eq!(
        app.world().resource::<AutostartStatus>(),
        &AutostartStatus {
            state: AutostartState::Enabled,
            last_error: None,
        }
    );
    assert_eq!(
        drain_changed(&app, &mut cursor),
        vec![AutostartChanged {
            state: AutostartState::Enabled,
            error: None,
        }]
    );

    app.world_mut()
        .resource_mut::<AutostartBackend>()
        .forced_error = Some(AutostartError::Backend("approval denied".to_string()));
    app.world_mut().write_message(DisableAutostartRequest);
    app.update();
    assert_eq!(
        app.world().resource::<AutostartStatus>(),
        &AutostartStatus {
            state: AutostartState::Enabled,
            last_error: Some(AutostartError::Backend("approval denied".to_string())),
        }
    );
    assert_eq!(
        drain_changed(&app, &mut cursor),
        vec![AutostartChanged {
            state: AutostartState::Enabled,
            error: Some(AutostartError::Backend("approval denied".to_string())),
        }]
    );

    app.world_mut()
        .resource_mut::<AutostartBackend>()
        .forced_error = None;
    app.world_mut().write_message(DisableAutostartRequest);
    app.update();
    assert_eq!(
        app.world().resource::<AutostartStatus>(),
        &AutostartStatus {
            state: AutostartState::Disabled,
            last_error: None,
        }
    );
    assert_eq!(
        drain_changed(&app, &mut cursor),
        vec![AutostartChanged {
            state: AutostartState::Disabled,
            error: None,
        }]
    );
}

#[test]
fn memory_backend_preserves_requires_approval_state_on_query() {
    let mut app = App::new();
    app.add_plugins(AutostartPlugin)
        .insert_resource(sample_config())
        .insert_resource(AutostartBackend {
            kind: AutostartBackendKind::Memory,
            root: None,
            memory_state: AutostartState::RequiresApproval,
            forced_error: None,
        });
    let mut cursor = MessageCursor::default();

    app.world_mut().write_message(QueryAutostartRequest);
    app.update();

    assert_eq!(
        app.world().resource::<AutostartStatus>().state,
        AutostartState::RequiresApproval
    );
    assert_eq!(
        drain_changed(&app, &mut cursor),
        vec![AutostartChanged {
            state: AutostartState::RequiresApproval,
            error: None,
        }]
    );
}

#[test]
fn directory_backend_writes_queries_and_removes_entry_in_tempdir() {
    let temp = tempfile::tempdir().expect("create tempdir");
    let config = sample_config();
    let mut app = App::new();
    app.add_plugins(AutostartPlugin)
        .insert_resource(config.clone())
        .insert_resource(AutostartBackend {
            kind: AutostartBackendKind::Directory,
            root: Some(temp.path().to_path_buf()),
            memory_state: AutostartState::Unknown,
            forced_error: None,
        });
    let mut cursor = MessageCursor::default();

    app.world_mut().write_message(QueryAutostartRequest);
    app.update();
    assert_eq!(
        app.world().resource::<AutostartStatus>().state,
        AutostartState::Disabled
    );
    assert_eq!(drain_changed(&app, &mut cursor).len(), 1);

    app.world_mut().write_message(EnableAutostartRequest);
    app.update();
    assert_eq!(
        app.world().resource::<AutostartStatus>(),
        &AutostartStatus {
            state: AutostartState::Enabled,
            last_error: None,
        }
    );
    let entries: Vec<_> = fs::read_dir(temp.path())
        .expect("read tempdir")
        .map(|entry| entry.expect("dir entry").path())
        .collect();
    assert_eq!(entries.len(), 1);
    let file_name = entries[0]
        .file_name()
        .expect("entry file name")
        .to_string_lossy();
    assert!(file_name.starts_with("ai.vmux.desktop."));
    let written = fs::read_to_string(&entries[0]).expect("read generated autostart file");
    assert!(written.contains("/Applications/Vmux.app/Contents/MacOS/vmux_desktop"));
    assert!(written.contains("--profile"));
    assert!(written.contains("personal"));

    app.world_mut().write_message(QueryAutostartRequest);
    app.update();
    assert_eq!(
        app.world().resource::<AutostartStatus>().state,
        AutostartState::Enabled
    );

    app.world_mut().write_message(DisableAutostartRequest);
    app.update();
    assert_eq!(
        app.world().resource::<AutostartStatus>(),
        &AutostartStatus {
            state: AutostartState::Disabled,
            last_error: None,
        }
    );
    assert_eq!(fs::read_dir(temp.path()).expect("read tempdir").count(), 0);

    app.world_mut().write_message(DisableAutostartRequest);
    app.update();
    assert_eq!(
        app.world().resource::<AutostartStatus>(),
        &AutostartStatus {
            state: AutostartState::Disabled,
            last_error: None,
        }
    );
}

#[test]
fn launch_agent_plist_generates_escaped_xml_and_validates_config() {
    let config = AutostartConfig {
        app_id: "ai.vmux.desktop".to_string(),
        display_name: "Vmux & Friends".to_string(),
        executable: PathBuf::from("/Applications/Vmux & Co.app/Contents/MacOS/vmux"),
        args: vec![
            "--title".to_string(),
            "<hello \"world\" & 'friends'>".to_string(),
        ],
        hidden: true,
    };

    let file_name = LaunchAgentFileName::try_from(&config).expect("valid plist filename");
    assert_eq!(file_name.as_ref(), "ai.vmux.desktop.plist");

    let plist = LaunchAgentPlist::try_from(&config).expect("valid plist xml");
    let xml = plist.as_ref();
    assert!(xml.starts_with("<?xml version=\"1.0\" encoding=\"UTF-8\"?>"));
    assert!(xml.contains("<key>Label</key>\n\t<string>ai.vmux.desktop</string>"));
    assert!(xml.contains("<string>/Applications/Vmux &amp; Co.app/Contents/MacOS/vmux</string>"));
    assert!(
        xml.contains("<string>&lt;hello &quot;world&quot; &amp; &apos;friends&apos;&gt;</string>")
    );
    assert!(xml.contains("<key>RunAtLoad</key>\n\t<true/>"));
    assert!(xml.contains("<key>ProcessType</key>\n\t<string>Background</string>"));

    let bad_id = AutostartConfig {
        app_id: "../escape".to_string(),
        ..config.clone()
    };
    assert_eq!(
        LaunchAgentPlist::try_from(&bad_id),
        Err(CodecError::AppIdPathTraversal)
    );

    let empty_exe = AutostartConfig {
        executable: PathBuf::new(),
        ..config
    };
    assert_eq!(
        LaunchAgentPlist::try_from(&empty_exe),
        Err(CodecError::EmptyExecutable)
    );
}

#[test]
fn desktop_entry_generates_xdg_quoting_and_escaping() {
    let config = AutostartConfig {
        app_id: "ai.vmux.desktop".to_string(),
        display_name: "Vmux\\Desktop\nPreview".to_string(),
        executable: PathBuf::from("/opt/My Apps/vmux"),
        args: vec![
            "--flag".to_string(),
            "value with \"quotes\" $HOME `tick` 100%".to_string(),
            String::new(),
        ],
        hidden: true,
    };

    let file_name = DesktopFileName::try_from(&config).expect("valid desktop filename");
    assert_eq!(file_name.as_ref(), "ai.vmux.desktop.desktop");

    let entry = DesktopEntry::try_from(&config).expect("valid desktop entry");
    let text = entry.as_ref();
    assert!(text.contains("[Desktop Entry]\n"));
    assert!(text.contains("Type=Application\n"));
    assert!(text.contains("Name=Vmux\\\\Desktop\\nPreview\n"));
    assert!(text.contains(
        "Exec=\"/opt/My Apps/vmux\" --flag \"value with \\\"quotes\\\" \\$HOME \\`tick\\` 100%%\" \"\"\n"
    ));
    assert!(text.contains("Terminal=false\n"));
    assert!(text.contains("X-GNOME-Autostart-enabled=true\n"));
    assert!(text.contains("NoDisplay=true\n"));
}

#[test]
fn windows_run_entry_formats_registry_spec_and_quotes_arguments() {
    let config = AutostartConfig {
        app_id: "ai.vmux.desktop".to_string(),
        display_name: "Vmux".to_string(),
        executable: PathBuf::from(r"C:\Program Files\Vmux\vmux.exe"),
        args: vec![
            "--workspace".to_string(),
            r#"C:\Users\dev\my "quoted" dir\"#.to_string(),
        ],
        hidden: false,
    };

    let entry = WindowsRunEntry::try_from(&config).expect("valid windows run entry");
    assert_eq!(
        entry.key_path,
        r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run"
    );
    assert_eq!(entry.value_name, "ai.vmux.desktop");
    assert_eq!(
        entry.command,
        r#""C:\Program Files\Vmux\vmux.exe" --workspace "C:\Users\dev\my \"quoted\" dir\\""#
    );
}

#[test]
fn second_instance_args_received_dispatches_through_bevy_messages() {
    let mut app = App::new();
    app.add_plugins(AutostartPlugin)
        .init_resource::<RecordedSecondInstances>()
        .add_systems(Update, capture_second_instances);

    let payload = SecondInstanceArgsReceived {
        args: vec!["--open".to_string(), "https://vmux.ai".to_string()],
        cwd: Some(PathBuf::from("/tmp/project")),
    };
    app.world_mut().write_message(payload.clone());
    app.update();

    let recorded = app.world().resource::<RecordedSecondInstances>();
    assert_eq!(recorded.0, vec![payload]);
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
#[test]
fn native_backend_uses_injected_autostart_env_config_without_mutating_env() {
    let temp = tempfile::tempdir().expect("create tempdir");
    let mut app = App::new();
    app.insert_resource(AutostartEnvConfig {
        default_root: Some(temp.path().to_path_buf()),
    })
    .add_plugins(AutostartPlugin)
    .insert_resource(sample_config());

    app.world_mut().write_message(EnableAutostartRequest);
    app.update();
    assert_eq!(
        app.world().resource::<AutostartStatus>(),
        &AutostartStatus {
            state: AutostartState::Enabled,
            last_error: None,
        }
    );
    assert_eq!(fs::read_dir(temp.path()).expect("read tempdir").count(), 1);

    app.world_mut().write_message(DisableAutostartRequest);
    app.update();
    assert_eq!(
        app.world().resource::<AutostartStatus>().state,
        AutostartState::Disabled
    );
    assert_eq!(fs::read_dir(temp.path()).expect("read tempdir").count(), 0);
}
