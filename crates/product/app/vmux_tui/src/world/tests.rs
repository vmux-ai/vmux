use std::fs;
use std::path::PathBuf;

use bevy_ecs::system::SystemState;
use bevy_input::ButtonState;
use bevy_input::keyboard::KeyboardInput;
use vmux_api::protocol::ClientMessage;
use vmux_api::protocol::ProcessId;
use vmux_ecs::{PageMetadata, UiEvent, UiState};
use vmux_layout::event::TabCreateRequest;
use vmux_setting::SettingPlugin;
use vmux_setting::event::SettingsRequest;
use vmux_shortcut::PendingPrefix;
use vmux_transport::ServiceRequest;

use super::*;
use crate::input::DecodedKey;
use crate::theme::ThemePreset;

fn boot_test_app(cols: u16, rows: u16, store_root: PathBuf, config: DesktopConfig) -> App {
    let mut app = App::new();
    app.add_plugins(TuiRuntimePlugin {
        cols,
        rows,
        store_root,
        config,
        prefer_daemon: false,
    });
    app.finish();
    app.cleanup();
    for _ in 0..6 {
        app.update();
    }
    app
}

fn projection_layout_ui(app: &mut App) -> Option<LayoutUiState> {
    let mut state: SystemState<LayoutProjection> = SystemState::new(app.world_mut());
    state.get(app.world()).unwrap().layout_ui()
}

fn projection_pane_count(app: &mut App) -> usize {
    let mut state: SystemState<LayoutProjection> = SystemState::new(app.world_mut());
    state.get(app.world()).unwrap().pane_count()
}

fn projection_focused_terminal(app: &mut App) -> Option<(Entity, ProcessId)> {
    let mut state: SystemState<LayoutProjection> = SystemState::new(app.world_mut());
    state.get(app.world()).unwrap().focused_terminal()
}

fn projection_pane_views(app: &mut App, ws: Rect, gap: bool) -> Vec<PaneView> {
    let mut state: SystemState<LayoutProjection> = SystemState::new(app.world_mut());
    state.get(app.world()).unwrap().pane_views(ws, gap).0
}

fn press_key(app: &mut App, bytes: &[u8]) {
    let window = app
        .world_mut()
        .query_filtered::<Entity, With<PrimaryWindow>>()
        .iter(app.world())
        .next()
        .unwrap();
    let decoded = DecodedKey::parse(bytes).unwrap();
    app.world_mut()
        .resource_mut::<Messages<KeyboardInput>>()
        .write_batch(decoded.keyboard_events(ButtonState::Pressed, window));
    app.update();
    app.world_mut()
        .resource_mut::<Messages<KeyboardInput>>()
        .write_batch(decoded.keyboard_events(ButtonState::Released, window));
    app.update();
}

#[test]
fn workspace_store_persists_and_restores_active_space_across_tui_sessions() {
    let dir = vmux_test::TestTempDir::new("vmux-tui-world").unwrap();
    let store_root = dir.path().to_path_buf();
    let mut first = boot_test_app(
        120,
        36,
        store_root.clone(),
        DesktopConfig::for_test(dir.path()),
    );
    let webview = {
        let mut state: SystemState<LayoutProjection> = SystemState::new(first.world_mut());
        state
            .get(first.world())
            .unwrap()
            .layout_entity()
            .expect("layout webview must exist")
    };
    first.world_mut().trigger(UiEvent {
        page: webview,
        payload: vmux_api::space::SpaceCreateRequest {
            name: "mistral".into(),
        },
    });
    for _ in 0..8 {
        first.update();
    }
    let save_path = first
        .world_mut()
        .query_filtered::<&vmux_store::StorePath, With<vmux_store::AutoSave<vmux_contract::store::WorkspaceStore>>>()
        .iter(first.world())
        .next()
        .expect("WorkspaceStore must be registered")
        .0
        .clone();
    first
        .world_mut()
        .write_message(vmux_contract::store::WorkspaceSaveRequest {
            path: save_path.clone(),
        });
    first.update();
    assert!(save_path.is_file(), "store.ron must be persisted on save");
    drop(first);

    let mut second = boot_test_app(120, 36, store_root, DesktopConfig::for_test(dir.path()));
    let active_space = projection_layout_ui(&mut second)
        .and_then(|ui| ui.spaces.spaces.into_iter().find(|s| s.is_active))
        .map(|s| s.id);
    assert_eq!(
        active_space.as_deref(),
        Some("mistral"),
        "second TUI session must restore the exact last active Space via WorkspaceStorePlugin"
    );
}

#[test]
fn headless_desktop_plugins_project_ui_state_and_handle_shortcuts() {
    let dir = vmux_test::TestTempDir::new("vmux-tui-world").unwrap();
    let mut app = boot_test_app(
        120,
        40,
        dir.path().to_path_buf(),
        DesktopConfig::for_test(dir.path()),
    );
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
    while (projection_pane_count(&mut app) == 0
        || projection_focused_terminal(&mut app).is_none()
        || projection_layout_ui(&mut app).is_none_or(|ui| {
            ui.tab_strip.is_none() || ui.side_sheet.is_none() || ui.spaces.spaces.is_empty()
        }))
        && std::time::Instant::now() < deadline
    {
        app.update();
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let ui = projection_layout_ui(&mut app).expect("LayoutUiState must materialize headlessly");
    assert!(projection_pane_count(&mut app) >= 1);
    assert!(ui.tab_strip.is_some());
    assert!(ui.side_sheet.is_some());
    assert!(!ui.spaces.spaces.is_empty());

    let (_, pid) = projection_focused_terminal(&mut app).expect("terminal must spawn");
    app.world_mut()
        .write_message(ServiceRequest(ClientMessage::ProcessInput {
            process_id: pid,
            data: b"echo VMUX_ECS_OK\r".to_vec(),
        }));
    let ws = Rect {
        x: 1,
        y: 4,
        w: 100,
        h: 30,
    };
    let pty_deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
    let mut saw_output = false;
    while !saw_output && std::time::Instant::now() < pty_deadline {
        app.update();
        let views = projection_pane_views(&mut app, ws, false);
        saw_output = views.iter().any(|view| {
            view.viewport.as_ref().is_some_and(|vp| {
                vp.rows.iter().any(|(_, line)| {
                    line.spans
                        .iter()
                        .any(|span| span.text.contains("VMUX_ECS_OK"))
                })
            })
        });
        std::thread::sleep(std::time::Duration::from_millis(15));
    }
    assert!(saw_output, "TerminalUiState must project real PTY output");
    let views = projection_pane_views(&mut app, ws, false);
    assert!(
        views[0]
            .url
            .strip_prefix("vmux://terminal/")
            .is_some_and(|rest| !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit()))
    );

    let before = projection_pane_count(&mut app);
    press_key(&mut app, b"\x02");
    assert!(
        app.world_mut()
            .query::<&PendingPrefix>()
            .iter(app.world())
            .any(|prefix| prefix.accepted.is_some())
    );
    press_key(&mut app, b"%");
    for _ in 0..8 {
        app.update();
    }
    assert_eq!(projection_pane_count(&mut app), before + 1);

    press_key(&mut app, b"\x02");
    press_key(&mut app, b"s");
    for _ in 0..4 {
        app.update();
    }
    assert!(
        app.world_mut()
            .query::<&CommandTracker>()
            .single(app.world())
            .unwrap()
            .space_picker_requested
    );

    press_key(&mut app, b"\x02");
    press_key(&mut app, b"x");
    for _ in 0..8 {
        app.update();
    }
    assert_eq!(projection_pane_count(&mut app), before);
    assert!(
        !app.world_mut()
            .query::<&CommandTracker>()
            .single(app.world())
            .unwrap()
            .exit_requested
    );

    press_key(&mut app, b"\x02");
    press_key(&mut app, b"x");
    assert!(
        app.world_mut()
            .query::<&CommandTracker>()
            .single(app.world())
            .unwrap()
            .exit_requested
    );
}

#[test]
fn exiting_sole_shell_process_requests_tui_exit() {
    let dir = vmux_test::TestTempDir::new("vmux-tui-world").unwrap();
    let mut app = boot_test_app(
        100,
        30,
        dir.path().to_path_buf(),
        DesktopConfig::for_test(dir.path()),
    );
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
    while projection_focused_terminal(&mut app)
        .and_then(|(entity, _)| {
            app.world()
                .get::<UiState<TerminalUiState>>(entity)
                .and_then(|state| state.retained.as_ref())
        })
        .is_none()
        && std::time::Instant::now() < deadline
    {
        app.update();
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let (_, pid) = projection_focused_terminal(&mut app).expect("terminal must spawn");
    app.world_mut()
        .write_message(ServiceRequest(ClientMessage::ProcessInput {
            process_id: pid,
            data: b"exit\r".to_vec(),
        }));
    let exit_deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
    while !app
        .world_mut()
        .query::<&CommandTracker>()
        .single(app.world())
        .unwrap()
        .exit_requested
        && std::time::Instant::now() < exit_deadline
    {
        app.update();
        std::thread::sleep(std::time::Duration::from_millis(15));
    }
    assert!(
        app.world_mut()
            .query::<&CommandTracker>()
            .single(app.world())
            .unwrap()
            .exit_requested
    );
}

#[test]
fn closing_one_of_two_panes_keeps_tui_open() {
    let dir = vmux_test::TestTempDir::new("vmux-tui-world").unwrap();
    let mut app = boot_test_app(
        100,
        30,
        dir.path().to_path_buf(),
        DesktopConfig::for_test(dir.path()),
    );
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
    while projection_focused_terminal(&mut app).is_none() && std::time::Instant::now() < deadline {
        app.update();
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let (_, pid1) = projection_focused_terminal(&mut app).expect("first pane terminal must spawn");
    press_key(&mut app, b"\x02");
    press_key(&mut app, b"\"");
    let split_deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
    while projection_pane_count(&mut app) < 2 && std::time::Instant::now() < split_deadline {
        app.update();
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert_eq!(projection_pane_count(&mut app), 2);
    let term_deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    let mut pid2 = None;
    while std::time::Instant::now() < term_deadline {
        app.update();
        if let Some((entity, pid)) = projection_focused_terminal(&mut app)
            && pid != pid1
            && app
                .world()
                .get::<UiState<TerminalUiState>>(entity)
                .and_then(|state| state.retained.as_ref())
                .is_some()
        {
            pid2 = Some(pid);
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let pid2 = pid2.expect("second pane terminal must spawn");
    let close_deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
    let mut last_send = std::time::Instant::now() - std::time::Duration::from_secs(1);
    while projection_pane_count(&mut app) > 1 && std::time::Instant::now() < close_deadline {
        if last_send.elapsed() >= std::time::Duration::from_millis(250) {
            app.world_mut()
                .write_message(ServiceRequest(ClientMessage::ProcessInput {
                    process_id: pid2,
                    data: b"exit\r".to_vec(),
                }));
            last_send = std::time::Instant::now();
        }
        app.update();
        std::thread::sleep(std::time::Duration::from_millis(15));
    }
    for _ in 0..20 {
        app.update();
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert_eq!(projection_pane_count(&mut app), 1);
    assert!(
        !app.world_mut()
            .query::<&CommandTracker>()
            .single(app.world())
            .unwrap()
            .exit_requested,
        "exiting one of two panes must not exit the TUI"
    );

    press_key(&mut app, b"\x02");
    press_key(&mut app, b"%");
    let split_again = std::time::Instant::now() + std::time::Duration::from_secs(3);
    while projection_pane_count(&mut app) < 2 && std::time::Instant::now() < split_again {
        app.update();
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert_eq!(projection_pane_count(&mut app), 2);
    press_key(&mut app, b"\x02");
    press_key(&mut app, b"X");
    for _ in 0..16 {
        app.update();
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert_eq!(projection_pane_count(&mut app), 1);
    assert!(
        !app.world_mut()
            .query::<&CommandTracker>()
            .single(app.world())
            .unwrap()
            .exit_requested,
        "closing stack in one of two panes must not exit the TUI"
    );
}

#[test]
fn loads_registered_projects_from_vmux_project_filesystem_plugin() {
    let dir = vmux_test::TestTempDir::new("vmux-tui-world").unwrap();
    let root = dir.path().canonicalize().unwrap();
    let projects_dir = root.join("projects");
    let alpha_dir = projects_dir.join("alpha");
    let beta_dir = projects_dir.join("beta");
    fs::create_dir_all(&alpha_dir).unwrap();
    fs::create_dir_all(&beta_dir).unwrap();
    let store = format!(
        "(projects:{{\"vmux://projects/alpha\":(name:\"Alpha\",directory:\"{}\",repository:None,revision:1),\"vmux://projects/beta\":(name:\"Beta\",directory:\"{}\",repository:None,revision:1)}},hidden:[],archived:[],version:1)",
        alpha_dir.display(),
        beta_dir.display()
    );
    fs::write(projects_dir.join(".projects.ron"), store).unwrap();
    let mut app = boot_test_app(100, 30, root.clone(), DesktopConfig::for_test(&root));
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
    let mut labels = Vec::new();
    while std::time::Instant::now() < deadline {
        app.update();
        if let Some(ui) = projection_layout_ui(&mut app) {
            labels = ui
                .projects
                .projects
                .iter()
                .map(|p| p.label.clone())
                .collect();
            if labels.len() == 2 {
                break;
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(15));
    }
    labels.sort();
    assert_eq!(labels, vec!["Alpha".to_string(), "Beta".to_string()]);
}

#[test]
fn closing_tab_removes_it_from_projected_tab_strip() {
    let dir = vmux_test::TestTempDir::new("vmux-tui-world").unwrap();
    let mut app = boot_test_app(
        100,
        30,
        dir.path().to_path_buf(),
        DesktopConfig::for_test(dir.path()),
    );
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
    while projection_layout_ui(&mut app)
        .and_then(|ui| ui.tab_strip)
        .is_none_or(|strip| strip.tabs.is_empty())
        && std::time::Instant::now() < deadline
    {
        app.update();
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert_eq!(
        projection_layout_ui(&mut app)
            .unwrap()
            .tab_strip
            .unwrap()
            .tabs
            .len(),
        1
    );
    let webview = {
        let mut state: SystemState<LayoutProjection> = SystemState::new(app.world_mut());
        state.get(app.world()).unwrap().layout_entity().unwrap()
    };
    app.world_mut().trigger(UiEvent {
        page: webview,
        payload: TabCreateRequest,
    });
    for _ in 0..8 {
        app.update();
    }
    assert_eq!(
        projection_layout_ui(&mut app)
            .unwrap()
            .tab_strip
            .unwrap()
            .tabs
            .len(),
        2
    );
    press_key(&mut app, b"\x02");
    press_key(&mut app, b"&");
    for _ in 0..8 {
        app.update();
    }
    assert_eq!(
        projection_layout_ui(&mut app)
            .unwrap()
            .tab_strip
            .unwrap()
            .tabs
            .len(),
        1
    );
}

#[test]
fn narrow_nested_vertical_split_does_not_panic_and_zoom_is_tab_scoped() {
    let dir = vmux_test::TestTempDir::new("vmux-tui-world").unwrap();
    let mut app = boot_test_app(
        80,
        24,
        dir.path().to_path_buf(),
        DesktopConfig::for_test(dir.path()),
    );
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
    while projection_pane_count(&mut app) == 0 && std::time::Instant::now() < deadline {
        app.update();
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    press_key(&mut app, b"\x02");
    press_key(&mut app, b"%");
    for _ in 0..8 {
        app.update();
    }
    let views = projection_pane_views(
        &mut app,
        Rect {
            x: 1,
            y: 1,
            w: 3,
            h: 10,
        },
        false,
    );
    assert_eq!(views.len(), 2);
    assert!(views.iter().all(|view| view.rect.w >= 1));

    press_key(&mut app, b"\x02");
    press_key(&mut app, b"z");
    for _ in 0..4 {
        app.update();
    }
    let is_zoomed = {
        let mut state: SystemState<LayoutProjection> = SystemState::new(app.world_mut());
        state.get(app.world()).unwrap().is_zoomed()
    };
    assert!(is_zoomed);
    let webview = {
        let mut state: SystemState<LayoutProjection> = SystemState::new(app.world_mut());
        state.get(app.world()).unwrap().layout_entity().unwrap()
    };
    app.world_mut().trigger(UiEvent {
        page: webview,
        payload: TabCreateRequest,
    });
    for _ in 0..8 {
        app.update();
    }
    let is_zoomed = {
        let mut state: SystemState<LayoutProjection> = SystemState::new(app.world_mut());
        state.get(app.world()).unwrap().is_zoomed()
    };
    assert!(!is_zoomed);
}

#[test]
fn headless_settings_ui_projects_sections_and_applies_live_updates() {
    let dir = vmux_test::TestTempDir::new("vmux-tui-world").unwrap();
    let mut app = boot_test_app(
        100,
        30,
        dir.path().to_path_buf(),
        DesktopConfig::for_test(dir.path()),
    );
    let settings_entity = app
        .world_mut()
        .spawn((
            Name::new("TUI settings"),
            Settings,
            PageMetadata {
                url: SettingPlugin::url().to_string(),
                ..Default::default()
            },
        ))
        .id();
    for _ in 0..4 {
        app.update();
    }
    let ui = app
        .world()
        .get::<UiState<SettingsUiState>>(settings_entity)
        .and_then(|state| state.retained.as_ref())
        .cloned()
        .expect("SettingsUiState must materialize headlessly");
    assert!(ui.sections.iter().any(|section| section.id == "appearance"));
    assert!(ui.sections.iter().any(|section| section.id == "terminal"));
    assert!(ui.sections.iter().any(|section| section.id == "shortcuts"));
    app.world_mut().trigger(UiEvent {
        page: settings_entity,
        payload: SettingsRequest {
            path: "layout.pane.gap".into(),
            value: serde_json::json!(12.0).into(),
        },
    });
    app.update();
    assert!(
        <LayoutSettings as vmux_feature::settings::SettingsSection>::get_in(app.world_mut())
            .unwrap()
            .pane
            .gap
            > 0.0
    );
    app.world_mut().trigger(UiEvent {
        page: settings_entity,
        payload: SettingsRequest {
            path: "terminal.themes[0].color_scheme".into(),
            value: serde_json::json!("tokyo-night").into(),
        },
    });
    app.update();
    let terminal =
        <vmux_terminal::TerminalSettings as vmux_feature::settings::SettingsSection>::get_in(
            app.world_mut(),
        )
        .unwrap();
    let resolved = vmux_terminal::TerminalTheme::resolve_from(terminal, &terminal.default_theme);
    assert_eq!(
        ThemePreset::parse(&resolved.color_scheme),
        Some(ThemePreset::TokyoNight)
    );
}

#[test]
fn settings_spaces_seed_without_duplicating_bootstrap_space_and_survive_restore() {
    let dir = vmux_test::TestTempDir::new("vmux-tui-world").unwrap();
    let store_root = dir.path().join("tui");
    fs::create_dir_all(&store_root).unwrap();
    let mut cfg = DesktopConfig::for_test(dir.path());
    if let Some(spaces) = cfg.spaces.as_mut() {
        spaces.spaces.clear();
        vmux_space::SpaceProjectRecord {
            space_id: "mistral".to_string(),
            project: vmux_space::SpaceProject::at(dir.path().to_string_lossy().into_owned()),
        }
        .remember_into(spaces);
        spaces
            .spaces
            .entry(BOOTSTRAP_SPACE_ID.to_owned())
            .or_default();
    }
    let mut first = boot_test_app(120, 36, store_root.clone(), cfg.clone());
    let space_ids: Vec<String> = first
        .world_mut()
        .query_filtered::<&SpaceId, With<Space>>()
        .iter(first.world())
        .map(|id| id.0.clone())
        .collect();
    let unique: std::collections::HashSet<String> =
        space_ids.iter().map(|id| id.to_ascii_lowercase()).collect();
    assert_eq!(
        space_ids.len(),
        unique.len(),
        "seeded settings spaces must not duplicate SpaceIds: {space_ids:?}"
    );
    assert!(
        unique.contains(BOOTSTRAP_SPACE_ID) && unique.contains("mistral"),
        "both bootstrap space and settings spaces must exist: {space_ids:?}"
    );
    let bootstrap_dir = first
        .world_mut()
        .query_filtered::<(&SpaceId, &EffectiveStartupDir), With<Space>>()
        .iter(first.world())
        .find(|(id, _)| id.0 == BOOTSTRAP_SPACE_ID)
        .and_then(|(_, dir)| dir.0.clone());
    assert_eq!(
        bootstrap_dir.and_then(|path| path.canonicalize().ok()),
        dir.path().canonicalize().ok(),
        "bootstrap space without explicit project must inherit launch cwd"
    );
    let webview = {
        let mut state: SystemState<LayoutProjection> = SystemState::new(first.world_mut());
        state
            .get(first.world())
            .unwrap()
            .layout_entity()
            .expect("layout webview must exist")
    };
    first.world_mut().trigger(UiEvent {
        page: webview,
        payload: vmux_api::space::SpaceCreateRequest {
            name: "alpha".into(),
        },
    });
    for _ in 0..8 {
        first.update();
    }
    let save_path = first
        .world_mut()
        .query_filtered::<&vmux_store::StorePath, With<vmux_store::AutoSave<vmux_contract::store::WorkspaceStore>>>()
        .iter(first.world())
        .next()
        .expect("WorkspaceStore must be registered")
        .0
        .clone();
    first
        .world_mut()
        .write_message(vmux_contract::store::WorkspaceSaveRequest {
            path: save_path.clone(),
        });
    first.update();
    assert!(save_path.is_file());
    drop(first);

    let mut second = boot_test_app(120, 36, store_root, cfg);
    let active_space = projection_layout_ui(&mut second)
        .and_then(|ui| ui.spaces.spaces.into_iter().find(|s| s.is_active))
        .map(|s| s.id);
    assert_eq!(
        active_space.as_deref(),
        Some("alpha"),
        "restored store with seeded settings spaces must pass unique SpaceId validation"
    );
}

#[test]
fn tui_and_desktop_share_spaces_active_space_and_projects_via_settings() {
    let dir = vmux_test::TestTempDir::new("vmux-tui-world").unwrap();
    let proj_dir = dir.path().join("dashboard");
    fs::create_dir_all(&proj_dir).unwrap();
    let desktop_store = dir.path().join("desktop-store");
    let tui_store = dir.path().join("tui-store");
    fs::create_dir_all(&desktop_store).unwrap();
    fs::create_dir_all(&tui_store).unwrap();

    let mut desktop_cfg = DesktopConfig::for_test(dir.path());
    let mut shared = desktop_cfg.spaces.take().unwrap();
    shared.spaces.clear();
    vmux_space::SpaceProjectRecord {
        space_id: "mistral".to_string(),
        project: vmux_space::SpaceProject::at(proj_dir.to_string_lossy().into_owned()),
    }
    .remember_into(&mut shared);
    if let Some(entry) = shared.spaces.get_mut("mistral") {
        entry.name = Some("Mistral".into());
        entry.order = Some(0);
        entry.profile = Some("tui-test".into());
        entry.active = true;
    }
    vmux_space::SpaceProjectRecord {
        space_id: "vmux".to_string(),
        project: vmux_space::SpaceProject::at(dir.path().to_string_lossy().into_owned()),
    }
    .remember_into(&mut shared);
    if let Some(entry) = shared.spaces.get_mut("vmux") {
        entry.name = Some("vmux".into());
        entry.order = Some(1);
        entry.profile = Some("tui-test".into());
    }
    let config_dir = tui_store.join("config");
    fs::create_dir_all(&config_dir).unwrap();
    let entries = vmux_feature::settings::SettingsSection::sparse_ron_entries(
        &shared,
        &vmux_space::SpaceConfig::default(),
    )
    .unwrap();
    let body = entries
        .into_iter()
        .map(|(k, v)| format!("    {k}: {v},"))
        .collect::<Vec<_>>()
        .join("\n");
    let serialized = format!("(\n{body}\n)\n");
    fs::write(config_dir.join("settings.ron"), serialized).unwrap();
    let mut tui = boot_test_app(120, 36, tui_store.clone(), desktop_cfg);
    let paths = tui
        .world_mut()
        .query::<&vmux_profile::ProfileDirectories>()
        .single(tui.world())
        .expect("profile directories must exist")
        .0
        .clone();
    assert!(
        paths.settings().starts_with(&tui_store),
        "isolated test settings must stay inside fixture dir, got {:?}",
        paths.settings()
    );
    let layout = projection_layout_ui(&mut tui).expect("layout ui must project");
    let ids: Vec<&str> = layout
        .spaces
        .spaces
        .iter()
        .map(|space| space.id.as_str())
        .collect();
    assert_eq!(
        ids,
        vec!["mistral", "vmux"],
        "bootstrapping from named settings spaces must not spawn an extra random bootstrap space"
    );
    let active = layout
        .spaces
        .spaces
        .iter()
        .find(|space| space.is_active)
        .expect("an active space must exist");
    assert_eq!(active.id, "mistral");
    assert_eq!(active.name, "Mistral");
    let spaces = <vmux_space::SpaceConfig as vmux_feature::settings::SettingsSection>::get_in(
        tui.world_mut(),
    )
    .unwrap()
    .clone();
    let doc = tui
        .world_mut()
        .query::<&vmux_setting::SettingsDocument>()
        .iter(tui.world())
        .next()
        .cloned();
    let global_dir = doc
        .as_ref()
        .and_then(|doc| doc.values.get("terminal"))
        .and_then(|terminal| terminal.get("startup_dir"))
        .and_then(serde_json::Value::as_str);
    let resolved = vmux_space::StartupDir::resolve(&spaces.spaces, global_dir, "mistral", None)
        .and_then(|dir| dir.path.canonicalize().ok());
    assert_eq!(resolved, proj_dir.canonicalize().ok());

    let webview = {
        let mut state: SystemState<LayoutProjection> = SystemState::new(tui.world_mut());
        state
            .get(tui.world())
            .unwrap()
            .layout_entity()
            .expect("layout webview must exist")
    };
    tui.world_mut().trigger(UiEvent {
        page: webview,
        payload: vmux_api::space::SpaceAttachRequest {
            space_id: "vmux".into(),
        },
    });
    for _ in 0..8 {
        tui.update();
    }
    let after_switch = projection_layout_ui(&mut tui).expect("layout ui after space switch");
    let switched = after_switch
        .spaces
        .spaces
        .iter()
        .find(|space| space.is_active)
        .expect("switched space must be active");
    assert_eq!(switched.id, "vmux");
    let active_panes = projection_pane_views(
        &mut tui,
        Rect {
            x: 0,
            y: 0,
            w: 100,
            h: 30,
        },
        false,
    );
    assert_eq!(
        active_panes.len(),
        1,
        "switching to a space with zero tabs must spawn a visible terminal pane instead of showing a blank screen"
    );
    assert_eq!(
        crate::theme::Theme::short_title("Terminal (/Users/demo/vmux)", 20),
        "vmux"
    );
}

#[test]
fn detach_live_terminals_emits_detach_only_for_persistent_service_and_persists_process_id() {
    let dir = vmux_test::TestTempDir::new("vmux-tui-world").unwrap();
    let store_root = dir.path().to_path_buf();
    let mut app = boot_test_app(
        100,
        30,
        store_root.clone(),
        DesktopConfig::for_test(dir.path()),
    );
    let (_, pid) = projection_focused_terminal(&mut app).expect("focused terminal must exist");
    let saved_on_stack = app
        .world_mut()
        .query::<&vmux_terminal::SavedTerminalProcess>()
        .iter(app.world())
        .any(|saved| saved.process_id == pid.to_string());
    assert!(
        saved_on_stack,
        "live terminal ProcessId must be synced onto its Stack for workspace store persistence"
    );

    app.world_mut().write_message(TuiDetachRequest);
    app.update();
    assert!(
        app.world()
            .get_resource::<vmux_transport::ServiceDetaching>()
            .is_none(),
        "embedded mode must not enter ServiceDetaching"
    );

    app.world_mut().spawn(vmux_transport::ServicePersistent);
    app.world_mut().write_message(TuiDetachRequest);
    app.update();
    assert!(
        app.world()
            .get_resource::<vmux_transport::ServiceDetaching>()
            .is_some(),
        "persistent daemon mode must mark ServiceDetaching on detach"
    );
}

#[test]
fn tui_runtime_installs_error_handler_and_handles_fallible_system() {
    fn fail_update() -> vmux_ecs::EcsResult {
        Err(vmux_ecs::BevyError::warning("recoverable tui failure"))
    }

    let dir = vmux_test::TestTempDir::new("vmux-tui-error-handler").unwrap();
    let mut app = boot_test_app(
        80,
        24,
        dir.path().to_path_buf(),
        DesktopConfig::for_test(dir.path()),
    );
    app.add_systems(Update, fail_update);
    app.update();

    assert!(app.is_plugin_added::<vmux_ecs::ErrorHandlerPlugin>());
    assert!(
        app.world()
            .contains_resource::<vmux_ecs::FallbackErrorHandler>()
    );
}
