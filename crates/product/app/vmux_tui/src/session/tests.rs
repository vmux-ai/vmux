use bevy_ecs::system::SystemState;

use super::*;
use crate::navigator::{FileNavigator, NavigatorMode};
use crate::render::FrameRects;
use crate::settings::SettingsModal;
use crate::world::{DesktopConfig, TuiRuntimePlugin};

fn boot_session_app(cols: u16, rows: u16, dir: &std::path::Path) -> App {
    let mut app = App::new();
    app.add_plugins((
        TuiRuntimePlugin {
            cols,
            rows,
            store_root: dir.to_path_buf(),
            config: DesktopConfig::for_test(dir),
            prefer_daemon: false,
        },
        TuiSessionPlugin {
            cols,
            rows,
            bar_position: BarPosition::Top,
            sidebar_width: None,
            theme: ThemePreset::default(),
            explicit_theme: true,
            color: true,
        },
    ));
    app.finish();
    app.cleanup();
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        app.update();
        let count = {
            let mut state: SystemState<LayoutProjection> = SystemState::new(app.world_mut());
            state.get(app.world()).unwrap().pane_count()
        };
        if count > 0 || Instant::now() >= deadline {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    app
}

fn sync_hit_map(app: &mut App, pane_gap: bool) -> (Option<Rect>, HitMap) {
    let (cols, rows, bar_position, sidebar_width) = app
        .world_mut()
        .query_filtered::<&TuiDisplay, With<PrimaryWindow>>()
        .iter(app.world())
        .next()
        .map(|d| (d.cols, d.rows, d.bar_position, d.sidebar_width))
        .unwrap();
    let (ui, panes, dividers) = {
        let mut state: SystemState<LayoutProjection> = SystemState::new(app.world_mut());
        let projection = state.get(app.world()).unwrap();
        let ui = projection.layout_ui().unwrap_or_default();
        let sidebar_open = ui.layout.map(|l| l.side_sheet_open).unwrap_or(true);
        let header_open = ui.layout.map(|l| l.header_open).unwrap_or(true);
        let FrameRects(_, _, ws) = FrameRects::from((
            crate::render::FrameLayout { cols, rows },
            sidebar_open,
            header_open,
            bar_position,
            sidebar_width,
        ));
        let (panes, dividers, _) = projection.pane_views(ws, pane_gap);
        (ui, panes, dividers)
    };
    let sidebar_open = ui.layout.map(|l| l.side_sheet_open).unwrap_or(true);
    let header_open = ui.layout.map(|l| l.header_open).unwrap_or(true);
    let FrameRects(side, _, _) = FrameRects::from((
        crate::render::FrameLayout { cols, rows },
        sidebar_open,
        header_open,
        bar_position,
        sidebar_width,
    ));
    let (_, hits) = crate::render::frame::FrameCanvas { cols, rows }.build(
        (&ui, &panes, &dividers),
        (bar_position, sidebar_width, false, &[]),
        (ThemePreset::default(), None, true),
        (pane_gap, false, false),
        crate::render::frame::FrameOverlays::default(),
    );
    let window = app
        .world_mut()
        .query_filtered::<Entity, With<PrimaryWindow>>()
        .iter(app.world())
        .next()
        .unwrap();
    app.world_mut().entity_mut(window).insert(hits.clone());
    (side, hits)
}

fn send_input(app: &mut App, bytes: &[u8]) {
    let mut query = app
        .world_mut()
        .query_filtered::<&mut TuiInputQueue, With<PrimaryWindow>>();
    let mut queue = query.single_mut(app.world_mut()).unwrap();
    queue.chunks.push_back((bytes.to_vec(), true));
    app.update();
}

fn split_pane(app: &mut App, key: &[u8]) {
    send_input(app, b"\x02");
    for _ in 0..3 {
        app.update();
    }
    send_input(app, key);
    for _ in 0..8 {
        app.update();
    }
}

#[test]
fn sidebar_edge_drag_resizes_clamps_and_releases_cleanly() {
    let dir = vmux_test::TestTempDir::new("vmux-tui-session").unwrap();
    let mut app = boot_session_app(120, 30, dir.path());
    let (side, hits) = sync_hit_map(&mut app, false);
    let start_x = side.unwrap().w;
    assert_eq!(hits.sidebar_x_end, start_x);

    let press = format!("\x1b[<0;{start_x};8M");
    send_input(&mut app, press.as_bytes());
    let active_width = app
        .world_mut()
        .query_filtered::<&SidebarResizeDrag, With<PrimaryWindow>>()
        .single(app.world())
        .unwrap()
        .active;
    assert_eq!(active_width, Some(start_x));

    send_input(&mut app, b"\x1b[<32;38;8M");
    let width = app
        .world_mut()
        .query_filtered::<&TuiDisplay, With<PrimaryWindow>>()
        .single(app.world())
        .unwrap()
        .sidebar_width;
    assert_eq!(width, Some(38));

    send_input(&mut app, b"\x1b[<32;5;8M");
    let min_width = app
        .world_mut()
        .query_filtered::<&TuiDisplay, With<PrimaryWindow>>()
        .single(app.world())
        .unwrap()
        .sidebar_width;
    assert_eq!(min_width, Some(16));

    send_input(&mut app, b"\x1b[<0;34;8m");
    let (display_w, drag_active) = app
        .world_mut()
        .query_filtered::<(&TuiDisplay, &SidebarResizeDrag), With<PrimaryWindow>>()
        .single(app.world())
        .unwrap();
    assert_eq!(display_w.sidebar_width, Some(34));
    assert_eq!(drag_active.active, None);
}

#[test]
fn pane_divider_drag_resizes_vertical_horizontal_intersection_and_boxed_splits() {
    let dir = vmux_test::TestTempDir::new("vmux-tui-session").unwrap();
    let mut app = boot_session_app(120, 30, dir.path());
    split_pane(&mut app, b"%");
    split_pane(&mut app, b"\"");

    let (_, hits) = sync_hit_map(&mut app, false);
    let v_div = hits
        .dividers
        .iter()
        .copied()
        .find(|d| d.axis == SplitAxis::Vertical)
        .expect("vertical divider must exist");

    let target_x = v_div.x + 10;
    let seq = format!(
        "\x1b[<0;{};{}M\x1b[<32;{};{}M\x1b[<0;{};{}m",
        v_div.x,
        v_div.y + 1,
        target_x,
        v_div.y + 1,
        target_x,
        v_div.y + 1
    );
    send_input(&mut app, seq.as_bytes());
    let prev_node = app.world().get::<Node>(v_div.previous).unwrap().flex_grow;
    let next_node = app.world().get::<Node>(v_div.next).unwrap().flex_grow;
    let prev_size = app
        .world()
        .get::<PaneSize>(v_div.previous)
        .unwrap()
        .flex_grow;
    let next_size = app.world().get::<PaneSize>(v_div.next).unwrap().flex_grow;
    assert!(
        prev_node > next_node,
        "left pane must grow on rightward drag"
    );
    assert!((prev_node + next_node - 2.0).abs() < 0.01);
    assert!((prev_node - prev_size).abs() < 0.001);
    assert!((next_node - next_size).abs() < 0.001);
    let drag_cleared = app
        .world_mut()
        .query_filtered::<&PaneResizeDrag, With<PrimaryWindow>>()
        .single(app.world())
        .unwrap()
        .targets
        .is_empty();
    assert!(drag_cleared);

    let (_, hits) = sync_hit_map(&mut app, false);
    let v_div = hits
        .dividers
        .iter()
        .copied()
        .find(|d| d.axis == SplitAxis::Vertical)
        .unwrap();
    let h_div = hits
        .dividers
        .iter()
        .copied()
        .find(|d| d.axis == SplitAxis::Horizontal)
        .unwrap();
    let before_v = app.world().get::<Node>(v_div.previous).unwrap().flex_grow;
    let before_h = app.world().get::<Node>(h_div.previous).unwrap().flex_grow;
    let junction_seq = format!(
        "\x1b[<0;{};{}M\x1b[<32;{};{}M\x1b[<0;{};{}m",
        v_div.x,
        h_div.y,
        v_div.x.saturating_sub(6),
        h_div.y.saturating_sub(3),
        v_div.x.saturating_sub(6),
        h_div.y.saturating_sub(3),
    );
    send_input(&mut app, junction_seq.as_bytes());
    let after_v = app.world().get::<Node>(v_div.previous).unwrap().flex_grow;
    let after_h = app.world().get::<Node>(h_div.previous).unwrap().flex_grow;
    assert!(
        after_v < before_v,
        "dragging T-junction left must shrink left pane"
    );
    assert!(
        after_h < before_h,
        "dragging T-junction up must shrink top pane"
    );

    let (_, boxed_hits) = sync_hit_map(&mut app, true);
    let boxed_v = boxed_hits
        .dividers
        .iter()
        .copied()
        .find(|d| d.axis == SplitAxis::Vertical)
        .expect("boxed mode must still expose divider hit handles");
    assert!(!boxed_v.visible);
    let before_left = app.world().get::<Node>(boxed_v.previous).unwrap().flex_grow;
    let seam_col = boxed_v.x.saturating_sub(1);
    let boxed_seq = format!(
        "\x1b[<0;{};{}M\x1b[<32;{};{}M\x1b[<0;{};{}m",
        seam_col,
        boxed_v.y + 2,
        seam_col.saturating_sub(8),
        boxed_v.y + 2,
        seam_col.saturating_sub(8),
        boxed_v.y + 2
    );
    send_input(&mut app, boxed_seq.as_bytes());
    let after_left = app.world().get::<Node>(boxed_v.previous).unwrap().flex_grow;
    assert!(
        after_left < before_left,
        "dragging boxed pane border seam left must shrink left pane"
    );
}

#[test]
fn space_picker_decodes_kitty_csi_u_and_sidebar_footer_clicks_take_priority() {
    let dir = vmux_test::TestTempDir::new("vmux-tui-session").unwrap();
    let mut app = boot_session_app(120, 30, dir.path());

    app.world_mut().spawn(SpacePickerModal {
        selected: 0,
        mode: SpacePickerMode::Browse,
    });
    send_input(&mut app, b"\x1b[110;5u");
    assert!(
        app.world_mut()
            .query::<&SpacePickerModal>()
            .iter(app.world())
            .next()
            .is_some()
    );
    send_input(&mut app, b"\x1b[27u");
    assert!(
        app.world_mut()
            .query::<&SpacePickerModal>()
            .iter(app.world())
            .next()
            .is_none()
    );

    let (_, mut hits) = sync_hit_map(&mut app, false);
    let files_row = hits.sidebar_files_row.unwrap();
    let settings_row = hits.sidebar_settings_row.unwrap();
    hits.sidebar_project_rows
        .push((files_row, "/tmp/colliding-project".to_owned()));
    hits.sidebar_add_project_row = Some(settings_row);
    let window = app
        .world_mut()
        .query_filtered::<Entity, With<PrimaryWindow>>()
        .single(app.world())
        .unwrap();
    app.world_mut().entity_mut(window).insert(hits.clone());

    let click_files = format!("\x1b[<0;2;{files_row}M");
    send_input(&mut app, click_files.as_bytes());
    let nav_mode = app
        .world_mut()
        .query::<&FileNavigator>()
        .iter(app.world())
        .next()
        .map(|nav| nav.mode.clone());
    assert_eq!(nav_mode, Some(NavigatorMode::Explore));

    send_input(&mut app, b"\x1b[27u");
    assert!(
        app.world_mut()
            .query::<&FileNavigator>()
            .iter(app.world())
            .next()
            .is_none()
    );

    app.world_mut().entity_mut(window).insert(hits);
    let click_settings = format!("\x1b[<0;2;{settings_row}M");
    send_input(&mut app, click_settings.as_bytes());
    assert!(
        app.world_mut()
            .query::<&SettingsModal>()
            .iter(app.world())
            .next()
            .is_some()
    );
}

#[test]
fn leader_colon_new_creates_space_with_bound_project_dir() {
    let dir = vmux_test::TestTempDir::new("vmux-tui-session").unwrap();
    let proj = vmux_test::TestTempDir::new("vmux-tui-session").unwrap();
    let proj_path = proj.path().to_string_lossy().into_owned();
    let mut app = boot_session_app(120, 30, dir.path());

    send_input(&mut app, b"\x02");
    for _ in 0..3 {
        app.update();
    }
    send_input(&mut app, b":");
    for _ in 0..3 {
        app.update();
    }
    assert!(
        app.world_mut()
            .query::<&CommandPromptModal>()
            .iter(app.world())
            .next()
            .is_some(),
        "leader + : must open tmux command prompt"
    );

    let cmd = format!("new mistral -c {proj_path}\r");
    send_input(&mut app, cmd.as_bytes());
    for _ in 0..10 {
        app.update();
    }
    assert!(
        app.world_mut()
            .query::<&CommandPromptModal>()
            .iter(app.world())
            .next()
            .is_none(),
        "submitting valid :new command must close prompt"
    );
    let active_space = {
        let mut state: SystemState<LayoutProjection> = SystemState::new(app.world_mut());
        let ui = state
            .get(app.world())
            .unwrap()
            .layout_ui()
            .unwrap_or_default();
        ui.spaces
            .spaces
            .into_iter()
            .find(|s| s.is_active)
            .map(|s| s.name)
    };
    assert_eq!(active_space.as_deref(), Some("mistral"));
    let spaces = <vmux_space::SpaceConfig as vmux_feature::settings::SettingsSection>::get_in(
        app.world_mut(),
    )
    .unwrap()
    .clone();
    let doc = app
        .world_mut()
        .query::<&vmux_setting::SettingsDocument>()
        .iter(app.world())
        .next()
        .cloned();
    let global_dir = doc
        .as_ref()
        .and_then(|doc| doc.values.get("terminal"))
        .and_then(|terminal| terminal.get("startup_dir"))
        .and_then(serde_json::Value::as_str);
    let resolved = vmux_space::StartupDir::resolve(&spaces.spaces, global_dir, "mistral", None);
    assert_eq!(
        resolved.and_then(|d| d.path.canonicalize().ok()),
        Some(proj.path().canonicalize().unwrap()),
        "new space must bind and resolve the -c project directory"
    );
}

#[test]
fn leader_bracket_enters_copy_mode_selects_and_renders_scroll_badge() {
    let dir = vmux_test::TestTempDir::new("vmux-tui-session").unwrap();
    let mut app = boot_session_app(100, 24, dir.path());
    let ready_deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < ready_deadline {
        app.update();
        let ready = {
            let mut state: SystemState<LayoutProjection> = SystemState::new(app.world_mut());
            state.get(app.world()).unwrap().focused_terminal().is_some()
        };
        if ready {
            break;
        }
        std::thread::sleep(Duration::from_millis(15));
    }
    send_input(&mut app, b"\x02");
    for _ in 0..3 {
        app.update();
    }
    send_input(&mut app, b"[");
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut entered = false;
    while Instant::now() < deadline {
        app.update();
        let in_copy = {
            let mut state: SystemState<LayoutProjection> = SystemState::new(app.world_mut());
            state.get(app.world()).unwrap().focused_terminal_copy_mode()
        };
        if in_copy {
            entered = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(15));
    }
    assert!(entered, "leader + [ must enter terminal copy mode");

    send_input(&mut app, b"vll");
    for _ in 0..6 {
        app.update();
        std::thread::sleep(Duration::from_millis(15));
    }
    let has_badge = {
        let mut state: SystemState<LayoutProjection> = SystemState::new(app.world_mut());
        let projection = state.get(app.world()).unwrap();
        let ui = projection.layout_ui().unwrap_or_default();
        let ws = Rect {
            x: 1,
            y: 2,
            w: 80,
            h: 20,
        };
        let (panes, dividers, _) = projection.pane_views(ws, false);
        let (frame, _) = crate::render::frame::FrameCanvas {
            cols: 100,
            rows: 24,
        }
        .build(
            (&ui, &panes, &dividers),
            (BarPosition::Top, None, false, &[]),
            (ThemePreset::Nord, None, true),
            (false, false, false),
            crate::render::frame::FrameOverlays::default(),
        );
        frame.contains('[') && frame.contains('/') && frame.contains(']')
    };
    assert!(
        has_badge,
        "copy mode pane must render top-right [n/total] badge"
    );

    send_input(&mut app, b"q");
    let exit_deadline = Instant::now() + Duration::from_secs(3);
    let mut exited = false;
    while Instant::now() < exit_deadline {
        app.update();
        let in_copy = {
            let mut state: SystemState<LayoutProjection> = SystemState::new(app.world_mut());
            state.get(app.world()).unwrap().focused_terminal_copy_mode()
        };
        if !in_copy {
            exited = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(15));
    }
    assert!(exited, "pressing q must exit copy mode");
}

#[test]
fn prompt_supports_cursor_editing_history_completion_settings_and_tmux_commands() {
    let dir = vmux_test::TestTempDir::new("vmux-tui-session").unwrap();
    let mut app = boot_session_app(120, 30, dir.path());

    send_input(&mut app, b"\x02");
    for _ in 0..3 {
        app.update();
    }
    send_input(&mut app, b":");
    for _ in 0..3 {
        app.update();
    }

    send_input(&mut app, b"rename-windo\x1b[D\x1b[Cw ops\r");
    for _ in 0..6 {
        app.update();
    }
    let renamed = app
        .world_mut()
        .query::<&vmux_layout::tab::Tab>()
        .iter(app.world())
        .any(|tab| tab.name == "ops");
    assert!(renamed, ":rename-window must update the active tab name");

    send_input(&mut app, b"\x02");
    for _ in 0..3 {
        app.update();
    }
    send_input(&mut app, b":");
    for _ in 0..3 {
        app.update();
    }
    send_input(&mut app, b"\x1b[A");
    app.update();
    let recalled = app
        .world_mut()
        .query::<&CommandPromptModal>()
        .single(app.world())
        .unwrap()
        .input
        .clone();
    assert_eq!(recalled, "rename-window ops");

    send_input(&mut app, b"\x15set layout.pane.gap 12\r");
    for _ in 0..6 {
        app.update();
    }
    assert_eq!(
        <LayoutSettings as vmux_feature::settings::SettingsSection>::get_in(app.world_mut())
            .unwrap()
            .pane
            .gap,
        12.0
    );

    send_input(&mut app, b"\x02");
    for _ in 0..3 {
        app.update();
    }
    send_input(&mut app, b":");
    for _ in 0..3 {
        app.update();
    }
    send_input(&mut app, b"set unknown.option.path 99\r");
    for _ in 0..4 {
        app.update();
    }
    let err = app
        .world_mut()
        .query::<&CommandPromptModal>()
        .single(app.world())
        .unwrap()
        .error
        .clone();
    assert!(err.is_some(), "invalid set-option must show error");
    assert_eq!(
        <LayoutSettings as vmux_feature::settings::SettingsSection>::get_in(app.world_mut())
            .unwrap()
            .pane
            .gap,
        12.0,
        "invalid set-option must leave LayoutSettings unchanged"
    );

    send_input(&mut app, b"\x15show layout.pane.gap\r");
    for _ in 0..4 {
        app.update();
    }
    let notice = app
        .world_mut()
        .query::<&CommandPromptModal>()
        .single(app.world())
        .unwrap()
        .notice
        .clone();
    assert!(
        notice.as_deref().is_some_and(|n| n.contains("12")),
        "show-options must display current value, got: {notice:?}"
    );

    send_input(&mut app, b"sync-panes on\r");
    for _ in 0..4 {
        app.update();
    }
    let synced_tabs = app
        .world_mut()
        .query_filtered::<Entity, With<vmux_layout::pane::SynchronizePanes>>()
        .iter(app.world())
        .count();
    assert_eq!(synced_tabs, 1, "sync-panes on must mark active tab synced");

    send_input(&mut app, b"lsk\r");
    for _ in 0..4 {
        app.update();
    }
    assert!(
        !app.world_mut()
            .query::<&TuiPasteBuffers>()
            .single(app.world())
            .unwrap()
            .entries
            .is_empty(),
        ":list-keys must populate bindings output"
    );

    send_input(&mut app, b"unknown-cmd-xyz\r");
    for _ in 0..4 {
        app.update();
    }
    send_input(&mut app, b"\x15\x1b[A");
    app.update();
    let recalled_err = app
        .world_mut()
        .query::<&CommandPromptModal>()
        .single(app.world())
        .unwrap()
        .input
        .clone();
    assert_eq!(
        recalled_err, "unknown-cmd-xyz",
        "failed submission must be immediately recallable from prompt history"
    );

    send_input(&mut app, b"\x15respawn-pane\r");
    for _ in 0..4 {
        app.update();
    }
    let respawn_err = app
        .world_mut()
        .query::<&CommandPromptModal>()
        .single(app.world())
        .unwrap()
        .error
        .clone();
    assert!(
        respawn_err.as_deref().is_some_and(|e| e.contains("-k")),
        "respawn-pane without -k must reject running pane, got: {respawn_err:?}"
    );

    let missing_pipe = dir.path().join("no-such-parent").join("pipe.log");
    let pipe_cmd = format!("\x15pipe-pane {}\r", missing_pipe.display());
    send_input(&mut app, pipe_cmd.as_bytes());
    for _ in 0..4 {
        app.update();
    }
    let pipe_err = app
        .world_mut()
        .query::<&CommandPromptModal>()
        .single(app.world())
        .unwrap()
        .error
        .clone();
    assert!(
        pipe_err.is_some(),
        "pipe-pane with nonexistent parent must return error"
    );

    #[cfg(unix)]
    {
        let fifo_path = dir.path().join("pipe.fifo");
        let c_path = std::ffi::CString::new(fifo_path.to_str().unwrap()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(c_path.as_ptr(), 0o600) }, 0);
        let fifo_cmd = format!("\x15pipe-pane {}\r", fifo_path.display());
        send_input(&mut app, fifo_cmd.as_bytes());
        for _ in 0..4 {
            app.update();
        }
        let fifo_err = app
            .world_mut()
            .query::<&CommandPromptModal>()
            .single(app.world())
            .unwrap()
            .error
            .clone();
        assert!(
            fifo_err
                .as_deref()
                .is_some_and(|e| e.contains("regular file")),
            "pipe-pane must reject FIFO without blocking, got: {fifo_err:?}"
        );
    }
}
