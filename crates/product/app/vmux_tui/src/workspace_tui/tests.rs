use std::fs;

use bevy_app::App;
use bevy_ecs::prelude::With;
use vmux_ecs::UiReceiveRaw;
use vmux_ecs::time::TimePlugin;
use vmux_ui::tui::{
    CellGrid, GridLayout, TuiKeyCode, TuiKeyEvent, TuiKeyModifiers, TuiPlugin, TuiSession,
    TuiTerminalInput,
};

use crate::page_host::PageLaunch;
use crate::workspace_tui::{
    CONTAINERS_PAGE_URL, EDITOR_PAGE_URL, EditorTuiInitRequest, KNOWLEDGE_PAGE_URL,
    KnowledgeTuiInitRequest, TASKS_PAGE_URL, TasksTuiInitRequest, WORKFLOWS_PAGE_URL,
    WorkflowsTuiInitRequest,
};

fn rendered_text(app: &mut App) -> String {
    let world = app.world_mut();
    let grid = world
        .query_filtered::<&CellGrid, With<TuiSession>>()
        .single(world)
        .expect("tui session grid");
    GridLayout::for_grid(grid).plain_text(grid)
}

fn send_key(app: &mut App, code: TuiKeyCode, ctrl: bool) {
    app.world_mut()
        .write_message(TuiTerminalInput::Key(TuiKeyEvent::with_modifiers(
            code,
            TuiKeyModifiers {
                ctrl,
                ..TuiKeyModifiers::default()
            },
        )));
    for _ in 0..4 {
        app.update();
    }
}

#[test]
fn editor_tui_edits_buffer_in_insert_mode_and_saves_to_disk() {
    let dir = vmux_test::TempDir::new("vmux-tui-workspace").unwrap();
    let file_path = dir.path().join("main.rs");
    fs::write(&file_path, "fn main() {}\n").unwrap();

    let mut app = App::new();
    app.add_plugins((
        TimePlugin,
        vmux_feature::RegistryPlugin,
        vmux_job::JobsPlugin,
        TuiPlugin::headless(100, 28),
    ));
    let page = PageLaunch::try_from((PageLaunch::for_test(EDITOR_PAGE_URL, None, false), &mut app))
        .expect("editor page")
        .page
        .unwrap();
    app.world_mut().write_message(UiReceiveRaw::from_event(
        page,
        EDITOR_PAGE_URL,
        (1, 1, 1),
        &EditorTuiInitRequest {
            workspace: dir.path().to_string_lossy().into_owned(),
            file: Some("main.rs".to_string()),
        },
    ));
    for _ in 0..4 {
        app.update();
    }
    let text = rendered_text(&mut app);
    assert!(text.contains("NORMAL"), "{text}");
    assert!(text.contains("fn main() {}"), "{text}");

    send_key(&mut app, TuiKeyCode::Char('o'), false);
    assert!(rendered_text(&mut app).contains("INSERT"));
    for ch in "let x = 1;".chars() {
        send_key(&mut app, TuiKeyCode::Char(ch), false);
    }
    send_key(&mut app, TuiKeyCode::Esc, false);
    send_key(&mut app, TuiKeyCode::Char('s'), true);

    let saved = fs::read_to_string(&file_path).unwrap();
    assert!(saved.contains("let x = 1;"), "saved={saved}");
}

#[test]
fn editor_tui_normalizes_absolute_file_path_syncs_selection_and_hides_sidebar() {
    let dir = vmux_test::TempDir::new("vmux-tui-workspace").unwrap();
    let src_dir = dir.path().join("src");
    fs::create_dir_all(&src_dir).unwrap();
    fs::write(src_dir.join("cache.rs"), "pub struct Cache;\n").unwrap();
    let router_path = src_dir.join("router.rs");
    fs::write(&router_path, "pub fn route() {}\n").unwrap();

    let mut app = App::new();
    app.add_plugins((
        TimePlugin,
        vmux_feature::RegistryPlugin,
        vmux_job::JobsPlugin,
        TuiPlugin::headless(100, 28),
    ));
    let page = PageLaunch::try_from((PageLaunch::for_test(EDITOR_PAGE_URL, None, false), &mut app))
        .expect("editor page")
        .page
        .unwrap();
    app.world_mut().write_message(UiReceiveRaw::from_event(
        page,
        EDITOR_PAGE_URL,
        (1, 1, 1),
        &EditorTuiInitRequest {
            workspace: dir.path().to_string_lossy().into_owned(),
            file: Some(router_path.to_string_lossy().into_owned()),
        },
    ));
    for _ in 0..4 {
        app.update();
    }
    let text = rendered_text(&mut app);
    assert!(text.contains("src/router.rs"), "{text}");
    assert!(text.contains("opened src/router.rs"), "{text}");
    assert!(!text.contains("/tmp/"), "must not leak temp path: {text}");
    assert!(
        !text.contains("/var/folders/"),
        "must not leak temp path: {text}"
    );
    assert!(
        !text.contains("FILES"),
        "explicit file open should hide FILES drawer by default: {text}"
    );

    send_key(&mut app, TuiKeyCode::Char('b'), true);
    let with_sidebar = rendered_text(&mut app);
    assert!(with_sidebar.contains("FILES"), "{with_sidebar}");
    assert!(with_sidebar.contains("src/router.rs"), "{with_sidebar}");
}

#[test]
fn knowledge_tasks_workflows_and_containers_pages_mount_and_render() {
    let dir = vmux_test::TempDir::new("vmux-tui-workspace").unwrap();
    let notes_dir = dir.path().join("knowledge");
    fs::create_dir_all(&notes_dir).unwrap();
    fs::write(
        notes_dir.join("plan.md"),
        "# Release Plan\nShip TUI pages.\n",
    )
    .unwrap();

    let tasks_dir = dir.path().join(".vmux/tasks");
    fs::create_dir_all(&tasks_dir).unwrap();
    fs::write(
        tasks_dir.join("vmx-804.md"),
        "---\nid: VMX-804\ntitle: Expand TUI parity\nstatus: backlog\npriority: high\n---\n\nAdd TUI pages.\n",
    )
    .unwrap();

    let wf_dir = dir.path().join(".github/workflows");
    fs::create_dir_all(&wf_dir).unwrap();
    fs::write(
        wf_dir.join("ci.yml"),
        "name: CI\njobs:\n  test:\n    runs-on: ubuntu-latest\n",
    )
    .unwrap();

    let mut k_app = App::new();
    k_app.add_plugins((
        TimePlugin,
        vmux_feature::RegistryPlugin,
        vmux_job::JobsPlugin,
        TuiPlugin::headless(100, 28),
    ));
    let k_page = PageLaunch::try_from((
        PageLaunch::for_test(KNOWLEDGE_PAGE_URL, None, false),
        &mut k_app,
    ))
    .expect("knowledge")
    .page
    .unwrap();
    k_app.world_mut().write_message(UiReceiveRaw::from_event(
        k_page,
        KNOWLEDGE_PAGE_URL,
        (1, 1, 1),
        &KnowledgeTuiInitRequest {
            root: Some(notes_dir.to_string_lossy().into_owned()),
        },
    ));
    for _ in 0..4 {
        k_app.update();
    }
    let k_text = rendered_text(&mut k_app);
    assert!(k_text.contains("plan.md"), "{k_text}");
    assert!(k_text.contains("Ship TUI pages."), "{k_text}");

    let mut t_app = App::new();
    t_app.add_plugins((
        TimePlugin,
        vmux_feature::RegistryPlugin,
        vmux_job::JobsPlugin,
        TuiPlugin::headless(100, 28),
    ));
    let t_page = PageLaunch::try_from((
        PageLaunch::for_test(TASKS_PAGE_URL, None, false),
        &mut t_app,
    ))
    .expect("tasks")
    .page
    .unwrap();
    t_app.world_mut().write_message(UiReceiveRaw::from_event(
        t_page,
        TASKS_PAGE_URL,
        (1, 1, 1),
        &TasksTuiInitRequest {
            workspace: dir.path().to_string_lossy().into_owned(),
        },
    ));
    for _ in 0..4 {
        t_app.update();
    }
    assert!(rendered_text(&mut t_app).contains("VMX-804"));
    send_key(&mut t_app, TuiKeyCode::Char('s'), false);
    let updated_task = fs::read_to_string(tasks_dir.join("vmx-804.md")).unwrap();
    assert!(
        updated_task.contains("status: in_progress"),
        "{updated_task}"
    );

    let mut w_app = App::new();
    w_app.add_plugins((
        TimePlugin,
        vmux_feature::RegistryPlugin,
        vmux_job::JobsPlugin,
        TuiPlugin::headless(100, 28),
    ));
    let w_page = PageLaunch::try_from((
        PageLaunch::for_test(WORKFLOWS_PAGE_URL, None, false),
        &mut w_app,
    ))
    .expect("workflows")
    .page
    .unwrap();
    w_app.world_mut().write_message(UiReceiveRaw::from_event(
        w_page,
        WORKFLOWS_PAGE_URL,
        (1, 1, 1),
        &WorkflowsTuiInitRequest {
            workspace: dir.path().to_string_lossy().into_owned(),
        },
    ));
    for _ in 0..4 {
        w_app.update();
    }
    assert!(rendered_text(&mut w_app).contains("CI"));

    let mut c_app = App::new();
    c_app.add_plugins((
        TimePlugin,
        vmux_feature::RegistryPlugin,
        vmux_job::JobsPlugin,
        TuiPlugin::headless(100, 28),
    ));
    PageLaunch::try_from((
        PageLaunch::for_test(CONTAINERS_PAGE_URL, None, false),
        &mut c_app,
    ))
    .expect("containers");
    for _ in 0..4 {
        c_app.update();
    }
    assert!(rendered_text(&mut c_app).contains("vmux containers"));
}
