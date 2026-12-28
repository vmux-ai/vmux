#![cfg(feature = "autostart")]

use std::fs;
use std::path::{Path, PathBuf};

use bevy_ecs::message::Message;
#[cfg(any(target_os = "macos", target_os = "linux"))]
use vmux_os::autostart::AutostartEnvConfig;
use vmux_os::autostart::{
    AutostartBackend, AutostartBackendKind, AutostartChanged, AutostartConfig, AutostartError,
    AutostartPlugin, AutostartState, AutostartStatus, CodecError, DesktopEntry, DesktopFileName,
    DisableAutostartRequest, EnableAutostartRequest, LaunchAgentFileName, LaunchAgentPlist,
    QueryAutostartRequest, SecondInstanceArgsReceived, WindowsRunEntry,
};
use vmux_test::{
    MessageRecorder, MessageRecorderPlugin, ScheduleAmbiguityPlugin, TempDirEnvironment,
    TempDirPlugin, TestApp,
};

struct AutostartFixture {
    app: TestApp,
}

impl AutostartFixture {
    fn memory(memory_state: AutostartState) -> Self {
        let mut app = TestApp::default().with_plugin(ScheduleAmbiguityPlugin::IGNORE);
        app.world_mut().spawn(sample_config());
        app.add_plugins(AutostartPlugin)
            .insert_resource(AutostartBackend {
                kind: AutostartBackendKind::Memory,
                root: None,
                memory_state,
                forced_error: None,
            });
        Self { app }
    }

    fn directory() -> Self {
        let mut app = TestApp::default().with_plugins((
            ScheduleAmbiguityPlugin::IGNORE,
            TempDirPlugin::new("vmux-autostart"),
        ));
        let root = app
            .assert_resource::<TempDirEnvironment>()
            .path()
            .to_path_buf();
        app.world_mut().spawn(sample_config());
        app.add_plugins(AutostartPlugin)
            .insert_resource(AutostartBackend {
                kind: AutostartBackendKind::Directory,
                root: Some(root),
                memory_state: AutostartState::Unknown,
                forced_error: None,
            });
        Self { app }
    }

    #[cfg(any(target_os = "macos", target_os = "linux"))]
    fn native_isolated() -> Self {
        let mut app = TestApp::default().with_plugins((
            ScheduleAmbiguityPlugin::IGNORE,
            TempDirPlugin::new("vmux-autostart-native"),
        ));
        let root = app
            .assert_resource::<TempDirEnvironment>()
            .path()
            .to_path_buf();
        app.world_mut().spawn(sample_config());
        app.insert_resource(AutostartEnvConfig {
            default_root: Some(root),
        })
        .add_plugins(AutostartPlugin);
        Self { app }
    }

    fn status(&mut self) -> AutostartStatus {
        let world = self.app.world_mut();
        world
            .query::<&AutostartStatus>()
            .single(world)
            .expect("single AutostartStatus")
            .clone()
    }

    fn send<M: Message>(&mut self, message: M) {
        self.app.send(message);
    }

    fn drain_changes(&mut self) -> Vec<AutostartChanged> {
        self.app.drain_messages::<AutostartChanged>()
    }

    fn set_forced_error(&mut self, error: Option<AutostartError>) {
        self.app
            .world_mut()
            .resource_mut::<AutostartBackend>()
            .forced_error = error;
    }

    fn temp_path(&self) -> &Path {
        self.app.assert_resource::<TempDirEnvironment>().path()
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

#[test]
fn memory_backend_handles_query_enable_disable_and_error_flows() {
    let mut fixture = AutostartFixture::memory(AutostartState::Disabled);

    fixture.send(QueryAutostartRequest);
    assert_eq!(
        fixture.status(),
        AutostartStatus {
            state: AutostartState::Disabled,
            last_error: None,
        }
    );
    assert_eq!(
        fixture.drain_changes(),
        vec![AutostartChanged {
            state: AutostartState::Disabled,
            error: None,
        }]
    );

    fixture.send(EnableAutostartRequest);
    assert_eq!(
        fixture.status(),
        AutostartStatus {
            state: AutostartState::Enabled,
            last_error: None,
        }
    );
    assert_eq!(
        fixture.drain_changes(),
        vec![AutostartChanged {
            state: AutostartState::Enabled,
            error: None,
        }]
    );

    fixture.set_forced_error(Some(AutostartError::Backend("approval denied".to_string())));
    fixture.send(DisableAutostartRequest);
    assert_eq!(
        fixture.status(),
        AutostartStatus {
            state: AutostartState::Enabled,
            last_error: Some(AutostartError::Backend("approval denied".to_string())),
        }
    );
    assert_eq!(
        fixture.drain_changes(),
        vec![AutostartChanged {
            state: AutostartState::Enabled,
            error: Some(AutostartError::Backend("approval denied".to_string())),
        }]
    );

    fixture.set_forced_error(None);
    fixture.send(DisableAutostartRequest);
    assert_eq!(
        fixture.status(),
        AutostartStatus {
            state: AutostartState::Disabled,
            last_error: None,
        }
    );
    assert_eq!(
        fixture.drain_changes(),
        vec![AutostartChanged {
            state: AutostartState::Disabled,
            error: None,
        }]
    );
}

#[test]
fn memory_backend_preserves_requires_approval_state_on_query() {
    let mut fixture = AutostartFixture::memory(AutostartState::RequiresApproval);

    fixture.send(QueryAutostartRequest);

    assert_eq!(fixture.status().state, AutostartState::RequiresApproval);
    assert_eq!(
        fixture.drain_changes(),
        vec![AutostartChanged {
            state: AutostartState::RequiresApproval,
            error: None,
        }]
    );
}

#[test]
fn directory_backend_writes_queries_and_removes_entry_in_tempdir() {
    let mut fixture = AutostartFixture::directory();

    fixture.send(QueryAutostartRequest);
    assert_eq!(fixture.status().state, AutostartState::Disabled);
    assert_eq!(fixture.drain_changes().len(), 1);

    fixture.send(EnableAutostartRequest);
    assert_eq!(
        fixture.status(),
        AutostartStatus {
            state: AutostartState::Enabled,
            last_error: None,
        }
    );
    let entries: Vec<_> = fs::read_dir(fixture.temp_path())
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

    fixture.send(QueryAutostartRequest);
    assert_eq!(fixture.status().state, AutostartState::Enabled);

    fixture.send(DisableAutostartRequest);
    assert_eq!(
        fixture.status(),
        AutostartStatus {
            state: AutostartState::Disabled,
            last_error: None,
        }
    );
    assert_eq!(
        fs::read_dir(fixture.temp_path())
            .expect("read tempdir")
            .count(),
        0
    );

    fixture.send(DisableAutostartRequest);
    assert_eq!(
        fixture.status(),
        AutostartStatus {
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
    let mut app = TestApp::default().with_plugins((
        ScheduleAmbiguityPlugin::IGNORE,
        AutostartPlugin,
        MessageRecorderPlugin::<SecondInstanceArgsReceived>::default(),
    ));

    let payload = SecondInstanceArgsReceived {
        args: vec!["--open".to_string(), "https://vmux.ai".to_string()],
        cwd: Some(PathBuf::from("/tmp/project")),
    };
    app.send(payload.clone());

    assert_eq!(
        app.assert_resource::<MessageRecorder<SecondInstanceArgsReceived>>()
            .0,
        vec![payload]
    );
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
#[test]
fn native_backend_uses_injected_autostart_env_config_without_mutating_env() {
    let mut fixture = AutostartFixture::native_isolated();

    fixture.send(EnableAutostartRequest);
    assert_eq!(
        fixture.status(),
        AutostartStatus {
            state: AutostartState::Enabled,
            last_error: None,
        }
    );
    assert_eq!(
        fs::read_dir(fixture.temp_path())
            .expect("read tempdir")
            .count(),
        1
    );

    fixture.send(DisableAutostartRequest);
    assert_eq!(fixture.status().state, AutostartState::Disabled);
    assert_eq!(
        fs::read_dir(fixture.temp_path())
            .expect("read tempdir")
            .count(),
        0
    );
}
