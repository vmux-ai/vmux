use super::*;
use bevy_app::AppExit;
use bevy_ecs::system::RunSystemOnce;
use moonshine_save::prelude::Save;
use std::time::{Duration, Instant};
use vmux_api::protocol::AcpModeOption;
use vmux_api::session::ModelOptionEntry;
use vmux_ecs::OperationState;
use vmux_test::TestTempDir;

struct Fixture {
    app: App,
    directory: TestTempDir,
}

impl Fixture {
    fn new(models: Option<&str>, modes: Option<&str>) -> Self {
        let directory = TestTempDir::new("vmux-session-prefs").unwrap();
        if let Some(data) = models {
            std::fs::write(directory.path().join("agent-models.json"), data).unwrap();
        }
        if let Some(data) = modes {
            std::fs::write(directory.path().join("agent-modes.json"), data).unwrap();
        }
        let mut app = App::new();
        app.add_plugins((
            vmux_ecs::time::TimePlugin,
            vmux_job::JobsPlugin,
            super::PreferencesPlugin,
        ));
        app.world_mut()
            .write_message(ProfileRequested(directory.path().to_path_buf()));
        Self { app, directory }
    }

    fn send<T: Message>(&mut self, request: T) {
        self.app.world_mut().write_message(request);
    }

    fn settle(&mut self) {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            self.app.update();
            let ready = self
                .app
                .world_mut()
                .run_system_once(|preferences: AgentPreferences| {
                    preferences.ready(Kind::Models) && preferences.ready(Kind::Modes)
                })
                .unwrap();
            let mut files = self
                .app
                .world_mut()
                .query::<(&File, &Revision, &BaseRevision)>();
            let settled = files
                .iter(self.app.world())
                .all(|(file, current, saved)| file.pending.is_none() && current.0 == saved.0);
            if ready && settled {
                return;
            }
            assert!(Instant::now() < deadline, "preference IO did not settle");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    fn model(&mut self, agent: &str) -> Option<String> {
        let agent = agent.to_string();
        self.app
            .world_mut()
            .run_system_once(move |preferences: AgentPreferences| {
                preferences.model(&agent).map(str::to_string)
            })
            .unwrap()
    }

    fn mode(&mut self, agent: &str) -> Option<String> {
        let agent = agent.to_string();
        self.app
            .world_mut()
            .run_system_once(move |preferences: AgentPreferences| {
                preferences.mode(&agent).map(str::to_string)
            })
            .unwrap()
    }

    fn stored(&self, kind: Kind) -> serde_json::Value {
        let canonical = self.directory.path().join("session-preferences.ron");
        if canonical.exists() {
            let store = super::codec::StoredSessionPreferences::try_from(
                std::fs::read(&canonical).unwrap().as_slice(),
            )
            .unwrap();
            return match kind {
                Kind::Models => serde_json::to_value(store.models).unwrap(),
                Kind::Modes => serde_json::to_value(store.modes).unwrap(),
            };
        }
        let legacy = match kind {
            Kind::Models => "agent-models.json",
            Kind::Modes => "agent-modes.json",
        };
        serde_json::from_slice(&std::fs::read(self.directory.path().join(legacy)).unwrap()).unwrap()
    }
}

#[test]
fn legacy_files_materialize_before_consumers_and_keep_agent_scope() {
    let models = r#"{"one":{"url":"invalid://old","selected":"kept","models":[{"id":"kept","name":"Kept"}]}}"#;
    let modes = r#"{"one":{"url":"invalid://old","selected":"ask","modes":[{"id":"ask","name":"Ask","description":null}]},"two":{"url":"","selected":"auto","modes":[]}}"#;
    let mut fixture = Fixture::new(Some(models), Some(modes));
    fixture.settle();
    assert_eq!(fixture.model("one").as_deref(), Some("kept"));
    assert_eq!(fixture.mode("one").as_deref(), Some("ask"));
    assert_eq!(fixture.mode("two").as_deref(), Some("auto"));
    assert!(fixture.mode("missing").is_none());
    let catalogs = fixture
        .app
        .world_mut()
        .run_system_once(|preferences: AgentPreferences| preferences.model_catalogs())
        .unwrap();
    assert_eq!(catalogs[0].url, "vmux://sessions/inbox?agent=one");
    let mut saved = fixture
        .app
        .world_mut()
        .query_filtered::<Entity, (With<state::Preference>, With<Save>)>();
    assert_eq!(saved.iter(fixture.app.world()).count(), 0);
}

#[test]
fn retained_inputs_use_current_options_and_the_latest_explicit_choice() {
    let mut fixture = Fixture::new(None, None);
    fixture.send(RememberModel {
        agent_id: "one".into(),
        model_id: "new".into(),
    });
    fixture.send(RememberModels {
        agent_id: "one".into(),
        url: "vmux://sessions/inbox?agent=one".into(),
        selected: "old".into(),
        models: vec![
            ModelOptionEntry {
                id: "old".into(),
                name: "Old".into(),
                description: String::new(),
            },
            ModelOptionEntry {
                id: "new".into(),
                name: "New".into(),
                description: String::new(),
            },
        ],
    });
    fixture.settle();
    assert_eq!(fixture.model("one").as_deref(), Some("new"));
    assert_eq!(fixture.stored(Kind::Models)["one"]["selected"], "new");
    fixture.send(RememberModel {
        agent_id: "one".into(),
        model_id: "missing".into(),
    });
    fixture.app.update();
    assert_eq!(fixture.model("one").as_deref(), Some("new"));
    fixture.send(RememberModels {
        agent_id: "one".into(),
        url: "vmux://sessions/inbox?agent=one".into(),
        selected: "fallback".into(),
        models: vec![ModelOptionEntry {
            id: "fallback".into(),
            name: "Fallback".into(),
            description: String::new(),
        }],
    });
    fixture.settle();
    assert_eq!(fixture.model("one").as_deref(), Some("fallback"));
}

#[test]
fn mode_roundtrip_preserves_order_and_optional_descriptions() {
    let mut fixture = Fixture::new(None, None);
    fixture.settle();
    fixture.send(RememberModes {
        agent_id: "one".into(),
        url: "vmux://sessions/inbox?agent=one".into(),
        selected: "second".into(),
        modes: vec![
            AcpModeOption {
                id: "second".into(),
                name: "Second".into(),
                description: None,
            },
            AcpModeOption {
                id: "first".into(),
                name: "First".into(),
                description: Some(String::new()),
            },
        ],
    });
    fixture.settle();
    let stored = fixture.stored(Kind::Modes);
    assert_eq!(stored["one"]["selected"], "second");
    assert_eq!(stored["one"]["modes"][0]["id"], "second");
    assert!(stored["one"]["modes"][0]["description"].is_null());
    assert_eq!(stored["one"]["modes"][1]["description"], "");
    let mut restored = Fixture::new(None, Some(&stored.to_string()));
    restored.settle();
    assert_eq!(restored.mode("one").as_deref(), Some("second"));
}

#[test]
fn quitting_flushes_the_latest_choice_before_an_older_queued_write() {
    let mut fixture = Fixture::new(None, None);
    fixture.settle();
    fixture.send(RememberMode {
        agent_id: "one".into(),
        mode_id: "first".into(),
    });
    fixture.app.update();
    fixture.send(RememberMode {
        agent_id: "one".into(),
        mode_id: "last".into(),
    });
    fixture.app.world_mut().write_message(AppExit::Success);
    fixture.app.update();
    assert_eq!(fixture.stored(Kind::Modes)["one"]["selected"], "last");
}

#[test]
fn failed_writes_retain_the_choice_and_rearm_on_a_later_input() {
    let modes = r#"{"one":{"url":"","selected":"old","modes":[{"id":"old","name":"Old"},{"id":"new","name":"New"}]}}"#;
    let mut fixture = Fixture::new(None, Some(modes));
    fixture.settle();
    let lock = fixture
        .directory
        .path()
        .join(".session-preferences.ron.lock");
    std::fs::remove_file(&lock).unwrap();
    std::fs::create_dir(&lock).unwrap();
    fixture.send(RememberMode {
        agent_id: "one".into(),
        mode_id: "new".into(),
    });
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        fixture.app.update();
        let mut failed = fixture
            .app
            .world_mut()
            .query_filtered::<&OperationState, With<vmux_ecs::OperationError>>();
        if failed
            .iter(fixture.app.world())
            .any(|state| *state == OperationState::Failed)
        {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "failed write was not acknowledged"
        );
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(fixture.mode("one").as_deref(), Some("new"));
    assert_eq!(fixture.stored(Kind::Modes)["one"]["selected"], "old");
    let mut failures = fixture
        .app
        .world_mut()
        .query_filtered::<Entity, With<vmux_ecs::OperationError>>();
    let before = failures.iter(fixture.app.world()).count();
    for _ in 0..5 {
        fixture.app.update();
    }
    assert_eq!(failures.iter(fixture.app.world()).count(), before);
    std::fs::remove_dir(&lock).unwrap();
    fixture.send(RetryPreferences { kind: Kind::Models });
    fixture.send(RememberMode {
        agent_id: "one".into(),
        mode_id: "new".into(),
    });
    fixture.settle();
    assert_eq!(fixture.stored(Kind::Modes)["one"]["selected"], "new");
}

#[test]
fn a_late_read_cannot_replace_the_new_profiles_preferences() {
    let models = r#"{"one":{"url":"","selected":"old","models":[]}}"#;
    let mut fixture = Fixture::new(Some(models), None);
    let lock_path = fixture
        .directory
        .path()
        .join(".session-preferences.ron.lock");
    let lock = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(lock_path)
        .unwrap();
    lock.lock().unwrap();
    fixture.app.update();
    let directory = TestTempDir::new("vmux-session-prefs").unwrap();
    std::fs::write(
        directory.path().join("agent-models.json"),
        r#"{"one":{"url":"","selected":"new","models":[]}}"#,
    )
    .unwrap();
    fixture.send(ProfileRequested(directory.path().to_path_buf()));
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        fixture.app.update();
        if fixture.model("one").as_deref() == Some("new") {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "replacement profile did not load"
        );
        std::thread::sleep(Duration::from_millis(1));
    }
    drop(lock);
    fixture.settle();
    assert_eq!(fixture.model("one").as_deref(), Some("new"));
}

#[test]
fn failed_initial_read_keeps_inputs_and_preserves_other_agents_on_recovery() {
    let modes = r#"{"one":{"selected":"old","modes":[{"id":"old","name":"Old"},{"id":"new","name":"New"}]},"two":{"selected":"auto","modes":[]}}"#;
    let mut fixture = Fixture::new(None, Some(modes));
    let lock = fixture
        .directory
        .path()
        .join(".session-preferences.ron.lock");
    std::fs::create_dir(&lock).unwrap();
    fixture.send(RememberMode {
        agent_id: "one".into(),
        mode_id: "new".into(),
    });
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        fixture.app.update();
        let mut failures = fixture.app.world_mut().query::<&vmux_ecs::OperationError>();
        if failures.iter(fixture.app.world()).next().is_some() {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "initial read failure was not reported"
        );
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(fixture.mode("one").is_none());
    assert_eq!(fixture.stored(Kind::Modes)["two"]["selected"], "auto");
    let mut queued = fixture.app.world_mut().query::<&RememberMode>();
    assert_eq!(queued.iter(fixture.app.world()).count(), 1);
    for _ in 0..5 {
        fixture.app.update();
    }
    assert_eq!(fixture.stored(Kind::Modes)["one"]["selected"], "old");
    std::fs::remove_dir(&lock).unwrap();
    fixture.send(RetryPreferences { kind: Kind::Models });
    fixture.send(RememberMode {
        agent_id: "one".into(),
        mode_id: "new".into(),
    });
    fixture.settle();
    assert_eq!(fixture.mode("one").as_deref(), Some("new"));
    assert_eq!(fixture.mode("two").as_deref(), Some("auto"));
    assert_eq!(fixture.stored(Kind::Modes)["one"]["selected"], "new");
    assert_eq!(fixture.stored(Kind::Modes)["two"]["selected"], "auto");
}

#[test]
fn quitting_during_initial_loading_applies_retained_choices_before_saving() {
    let modes = r#"{"one":{"selected":"old","modes":[{"id":"old","name":"Old"},{"id":"new","name":"New"}]},"two":{"selected":"auto","modes":[]}}"#;
    let mut fixture = Fixture::new(None, Some(modes));
    let lock = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(
            fixture
                .directory
                .path()
                .join(".session-preferences.ron.lock"),
        )
        .unwrap();
    lock.lock().unwrap();
    fixture.send(RememberMode {
        agent_id: "one".into(),
        mode_id: "new".into(),
    });
    fixture.app.update();
    assert!(fixture.mode("one").is_none());
    let release = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(50));
        drop(lock);
    });
    fixture.app.world_mut().write_message(AppExit::Success);
    fixture.app.update();
    release.join().unwrap();
    assert_eq!(fixture.stored(Kind::Modes)["one"]["selected"], "new");
    assert_eq!(fixture.stored(Kind::Modes)["two"]["selected"], "auto");
}

#[test]
fn switching_profiles_during_loading_retains_the_original_profiles_choices() {
    let modes = r#"{"one":{"selected":"old","modes":[{"id":"old","name":"Old"},{"id":"new","name":"New"}]}}"#;
    let mut fixture = Fixture::new(None, Some(modes));
    let lock = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(
            fixture
                .directory
                .path()
                .join(".session-preferences.ron.lock"),
        )
        .unwrap();
    lock.lock().unwrap();
    fixture.send(RememberMode {
        agent_id: "one".into(),
        mode_id: "new".into(),
    });
    fixture.app.update();
    let other = TestTempDir::new("vmux-session-prefs").unwrap();
    std::fs::write(
        other.path().join("agent-modes.json"),
        r#"{"one":{"selected":"other","modes":[]}}"#,
    )
    .unwrap();
    fixture.send(ProfileRequested(other.path().to_path_buf()));
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        fixture.app.update();
        if fixture.mode("one").as_deref() == Some("other") {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "replacement profile did not become ready"
        );
        std::thread::sleep(Duration::from_millis(1));
    }
    let mut queued = fixture.app.world_mut().query::<&RememberMode>();
    assert_eq!(queued.iter(fixture.app.world()).count(), 1);
    drop(lock);
    fixture.send(ProfileRequested(fixture.directory.path().to_path_buf()));
    fixture.settle();
    assert_eq!(fixture.mode("one").as_deref(), Some("new"));
    assert_eq!(fixture.stored(Kind::Modes)["one"]["selected"], "new");
}

#[test]
fn quitting_refuses_an_unavailable_lock_within_a_bounded_wait() {
    let modes = r#"{"one":{"selected":"old","modes":[]}}"#;
    let mut fixture = Fixture::new(None, Some(modes));
    let lock = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(
            fixture
                .directory
                .path()
                .join(".session-preferences.ron.lock"),
        )
        .unwrap();
    lock.lock().unwrap();
    fixture.send(RememberMode {
        agent_id: "one".into(),
        mode_id: "new".into(),
    });
    fixture.app.update();
    let release = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(4));
        drop(lock);
    });
    fixture.app.world_mut().write_message(AppExit::Success);
    let started = Instant::now();
    fixture.app.update();
    assert!(
        started.elapsed() < Duration::from_secs(3),
        "exit waited for the unbounded native lock"
    );
    assert_eq!(fixture.stored(Kind::Modes)["one"]["selected"], "old");
    release.join().unwrap();
}

#[test]
fn an_inactive_profiles_locks_cannot_starve_the_current_profiles_exit_save() {
    let models = r#"{"one":{"selected":"old","models":[{"id":"old","name":"Old"},{"id":"new","name":"New"}]}}"#;
    let modes = r#"{"one":{"selected":"old","modes":[{"id":"old","name":"Old"},{"id":"new","name":"New"}]}}"#;
    let mut fixture = Fixture::new(Some(models), Some(modes));
    let mut locks = Vec::new();
    {
        let lock = std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(
                fixture
                    .directory
                    .path()
                    .join(".session-preferences.ron.lock"),
            )
            .unwrap();
        lock.lock().unwrap();
        locks.push(lock);
    }
    fixture.send(RememberModel {
        agent_id: "one".into(),
        model_id: "new".into(),
    });
    fixture.send(RememberMode {
        agent_id: "one".into(),
        mode_id: "new".into(),
    });
    fixture.app.update();
    let other = TestTempDir::new("vmux-session-prefs").unwrap();
    std::fs::write(other.path().join("agent-modes.json"), modes).unwrap();
    fixture.send(ProfileRequested(other.path().to_path_buf()));
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        fixture.app.update();
        if fixture.mode("one").as_deref() == Some("old") {
            break;
        }
        assert!(Instant::now() < deadline, "current profile did not load");
        std::thread::sleep(Duration::from_millis(1));
    }
    let release = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(5));
        drop(locks);
    });
    fixture.send(RememberMode {
        agent_id: "one".into(),
        mode_id: "new".into(),
    });
    fixture.app.world_mut().write_message(AppExit::Success);
    fixture.app.update();
    let stored = super::codec::StoredSessionPreferences::try_from(
        std::fs::read(other.path().join("session-preferences.ron"))
            .unwrap()
            .as_slice(),
    )
    .unwrap();
    assert_eq!(stored.modes["one"].selected, "new");
    release.join().unwrap();
}

#[test]
fn malformed_mode_data_reports_failure_and_explicit_retry_replays_retained_input() {
    let mut fixture = Fixture::new(None, Some("{"));
    fixture.send(RememberMode {
        agent_id: "one".into(),
        mode_id: "new".into(),
    });
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        fixture.app.update();
        let failed = fixture
            .app
            .world_mut()
            .run_system_once(|preferences: AgentPreferences| {
                preferences.load_error(Kind::Modes).is_some()
            })
            .unwrap();
        if failed {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "mode loading failure was not exposed"
        );
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(
        std::fs::read_to_string(fixture.directory.path().join("agent-modes.json")).unwrap(),
        "{"
    );
    std::fs::write(fixture.directory.path().join("agent-modes.json"), r#"{"one":{"selected":"old","modes":[{"id":"old","name":"Old"},{"id":"new","name":"New"}]},"two":{"selected":"kept","modes":[]}}"#).unwrap();
    fixture.send(RetryPreferences { kind: Kind::Modes });
    fixture.settle();
    assert_eq!(fixture.mode("one").as_deref(), Some("new"));
    assert_eq!(fixture.mode("two").as_deref(), Some("kept"));
    assert!(
        fixture
            .app
            .world_mut()
            .run_system_once(|preferences: AgentPreferences| preferences
                .load_error(Kind::Modes)
                .is_none())
            .unwrap()
    );
}

#[test]
fn legacy_models_modes_and_onboarding_migrate_into_single_session_preferences_ron() {
    let directory = TestTempDir::new("vmux-session-prefs").unwrap();
    std::fs::write(
        directory.path().join("agent-models.json"),
        r#"{"one":{"url":"vmux://sessions/inbox?agent=one","selected":"m1","models":[{"id":"m1","name":"M1"}]}}"#,
    )
    .unwrap();
    std::fs::write(
        directory.path().join("agent-modes.json"),
        r#"{"one":{"url":"vmux://sessions/inbox?agent=one","selected":"ask","modes":[{"id":"ask","name":"Ask"}]}}"#,
    )
    .unwrap();
    std::fs::write(
        directory.path().join("onboarding.json"),
        r#"{"schema":2,"agent_id":"claude","session_id":"s1","paused":false,"setup_started":true,"replies":[],"key_entry_requested":false}"#,
    )
    .unwrap();

    let canonical = directory.path().join("session-preferences.ron");
    let onboarding = crate::preferences::file::FileJob::load_onboarding(&canonical).unwrap();
    assert_eq!(onboarding.agent_id, "claude");
    assert!(onboarding.setup_started);
    assert!(canonical.is_file());
    assert!(
        directory
            .path()
            .join("agent-models.json.migrated")
            .is_file()
    );
    assert!(directory.path().join("agent-modes.json.migrated").is_file());
    assert!(directory.path().join("onboarding.json.migrated").is_file());

    let mut updated = onboarding.clone();
    updated.paused = true;
    crate::preferences::file::FileJob::save_onboarding(&canonical, &updated).unwrap();

    let stored = super::codec::StoredSessionPreferences::try_from(
        std::fs::read(&canonical).unwrap().as_slice(),
    )
    .unwrap();
    assert_eq!(stored.models["one"].selected, "m1");
    assert_eq!(stored.modes["one"].selected, "ask");
    assert!(stored.onboarding.paused);
}
