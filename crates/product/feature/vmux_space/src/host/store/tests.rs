use bevy_reflect::prelude::*;
use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use vmux_ecs::PrimitivesPlugin;
use vmux_ecs::store::StoreAppExt;
use vmux_ecs::time::Clock;
use vmux_layout::settings::{
    FocusRingSettings, LayoutSettings, PaneSettings, SideSheetSettings, WindowSettings,
};
use vmux_setting::{AgentSettings, AppSettings, BrowserSettings, ShortcutSettings};

use super::persistence::Written;
use super::*;

mod autosave;
mod commit;
mod restore;
mod round_trip;

static ENV_LOCK: Mutex<()> = Mutex::new(());

struct HomeEnvGuard {
    _guard: MutexGuard<'static, ()>,
    old_home: Option<OsString>,
    old_tmpdir: Option<OsString>,
}

impl HomeEnvGuard {
    fn isolated() -> bool {
        let thread = std::thread::current();
        let name = thread.name().expect("test harness thread has no name");
        if std::env::var("VMUX_STORE_TEST_CHILD").as_deref() == Ok(name) {
            return false;
        }
        let home = tempfile::tempdir().expect("isolated test home");
        let output = std::process::Command::new(std::env::current_exe().expect("test executable"))
            .args(["--exact", name, "--nocapture", "--test-threads=1"])
            .env("VMUX_STORE_TEST_CHILD", name)
            .env_remove("VMUX_DATA_DIR")
            .env("HOME", home.path())
            .env("TMPDIR", home.path())
            .output()
            .expect("isolated test child");
        assert!(
            output.status.success(),
            "isolated test failed: {}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        true
    }

    fn use_temp_home(name: &str) -> Self {
        let thread = std::thread::current();
        assert_eq!(
            std::env::var("VMUX_STORE_TEST_CHILD").ok().as_deref(),
            thread.name(),
            "home fixture requires an isolated test subprocess"
        );
        let guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let old_home = std::env::var_os("HOME");
        let old_tmpdir = std::env::var_os("TMPDIR");
        let home = std::env::temp_dir().join(format!("vmux-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(&home).expect("create temp home");
        unsafe {
            std::env::set_var("HOME", &home);
            std::env::set_var("TMPDIR", &home);
        }
        Self {
            _guard: guard,
            old_home,
            old_tmpdir,
        }
    }
}

impl Drop for HomeEnvGuard {
    fn drop(&mut self) {
        unsafe {
            match &self.old_home {
                Some(home) => std::env::set_var("HOME", home),
                None => std::env::remove_var("HOME"),
            }
            match &self.old_tmpdir {
                Some(tmpdir) => std::env::set_var("TMPDIR", tmpdir),
                None => std::env::remove_var("TMPDIR"),
            }
        }
    }
}

fn test_settings() -> AppSettings {
    AppSettings {
        browser: BrowserSettings {
            startup_url: "about:blank".to_string(),
            ..Default::default()
        },
        layout: LayoutSettings {
            radius: 0.0,
            window: WindowSettings { padding: 0.0 },
            pane: PaneSettings::default(),
            side_sheet: SideSheetSettings::default(),
            focus_ring: FocusRingSettings::default(),
        },
        shortcuts: ShortcutSettings::default(),
        terminal: None,
        auto_update: false,
        update_channel: Default::default(),
        agent: AgentSettings::default(),
        spaces: Default::default(),
        projects: Default::default(),
        recording: Default::default(),
        editor: Default::default(),
        appearance: Default::default(),
    }
}

#[derive(Resource, Default)]
struct SaveCount(u32);

impl SaveCount {
    fn record(_: On<Written>, mut count: ResMut<Self>) {
        count.0 += 1;
    }
}

struct WorkspaceSaveFixture {
    app: App,
    clock: Clock,
    store: Entity,
    path: PathBuf,
    _home: HomeEnvGuard,
}

impl WorkspaceSaveFixture {
    fn finish_write(&mut self) {
        let deadline = Instant::now() + Duration::from_secs(3);
        while self.app.world().get::<PendingWrite>(self.store).is_some() {
            assert!(Instant::now() < deadline, "workspace writer did not finish");
            std::thread::sleep(Duration::from_millis(1));
            self.app.update();
        }
    }

    fn new(name: &str) -> Self {
        let home = HomeEnvGuard::use_temp_home(name);
        let clock = Clock::fake(1_700_000_000_000);
        let mut app = App::new();
        app.insert_resource(clock.clone())
            .add_plugins((
                (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
                (PrimitivesPlugin, SchemaPlugin),
            ))
            .register_stored::<Space>()
            .insert_resource(test_settings())
            .init_resource::<SaveCount>()
            .add_observer(SaveCount::record)
            .add_plugins(WorkspaceStorePlugin);
        app.world_mut().spawn((Save, Space, Name::new("Workspace")));
        app.update();
        let store = app
            .world_mut()
            .query_filtered::<Entity, With<AutoSave<WorkspaceStore>>>()
            .single(app.world())
            .unwrap();
        let path = app.world().get::<StorePath>(store).unwrap().0.clone();
        assert!(!path.exists());
        Self {
            app,
            clock,
            store,
            path,
            _home: home,
        }
    }
}

#[derive(Default)]
struct SerializationGate {
    state: Mutex<(bool, bool)>,
    changed: Condvar,
}

impl SerializationGate {
    fn enter(&self) -> bool {
        let mut state = self.state.lock().unwrap();
        state.0 = true;
        self.changed.notify_all();
        let deadline = Instant::now() + Duration::from_secs(3);
        while !state.1 {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return false;
            }
            state = self.changed.wait_timeout(state, remaining).unwrap().0;
        }
        true
    }

    fn wait_started(&self) {
        let state = self.state.lock().unwrap();
        let (state, _) = self
            .changed
            .wait_timeout_while(state, Duration::from_secs(3), |state| !state.0)
            .unwrap();
        assert!(state.0, "workspace serialization never started");
    }

    fn release(&self) {
        self.state.lock().unwrap().1 = true;
        self.changed.notify_all();
    }
}

#[derive(Component, Clone, Reflect)]
#[reflect(opaque)]
#[reflect(Component, Serialize)]
#[require(Save)]
struct BlockingValue(Arc<SerializationGate>);

impl serde::Serialize for BlockingValue {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if !self.0.enter() {
            return Err(serde::ser::Error::custom(
                "serialization was blocked on the input thread",
            ));
        }
        serializer.serialize_u32(1)
    }
}

fn registry_app() -> App {
    let mut app = App::new();
    app.add_plugins((bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin))
        .add_plugins((PrimitivesPlugin, SchemaPlugin));
    app
}

fn store_body_with_key(key: &str) -> String {
    format!(
        "(\n  resources: {{}},\n  entities: {{\n    1: (\n      components: {{\n        \"{key}\": (),\n      }},\n    ),\n  }},\n)\n"
    )
}
