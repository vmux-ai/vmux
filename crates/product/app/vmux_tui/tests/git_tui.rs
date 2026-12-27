#![cfg(feature = "runtime")]

use std::fs;
use std::path::Path;
use std::process::Command;
use std::thread;
use std::time::{Duration, Instant};

use bevy_app::App;
use bevy_ecs::prelude::With;
use vmux_api::address::PageAddressUiState;
use vmux_api::page_location::PageLocationUiState;
use vmux_api::{BinEvent, PageReady};
use vmux_contract::git_url::{BuiltGitPageUrl, GIT_PAGE_URL};
use vmux_ecs::time::TimePlugin;
use vmux_ecs::{PagePresented, UiReceiveRaw, UiSurface};
use vmux_git::event::{
    GitBranchCollectionSelectRequest, GitBranchDraftRequest, GitBranchFileSelectRequest,
    GitBranchPromptCloseRequest, GitBranchPromptOpenRequest, GitBranchSelectRequest,
    GitBranchSubmitRequest, GitCatalogNextRequest, GitCatalogRetryRequest, GitCommitDraftRequest,
    GitCommitRequest, GitCommitSelectRequest, GitCommitSubmitRequest, GitDiffNextRequest,
    GitDiffRetryRequest, GitDiscardFileRequest, GitDiscardRequest, GitFileSelectRequest,
    GitHunkRequest, GitKeyRequest, GitPanelSelectRequest, GitRepositoryRequest,
    GitShortcutHelpRequest, GitStageRequest, GitStashSelectRequest, GitUnstageRequest,
};
use vmux_git::state::GitUiState;
use vmux_tui::git_tui::{GitTuiPlugin, Page as GitTuiPage};
use vmux_ui::tui::prelude::*;
use vmux_ui::tui::{CellGrid, GridLayout, TuiSession, TuiTerminalInput};

fn git(dir: &Path, args: &[&str]) {
    let status = Command::new("git")
        .current_dir(dir)
        .args(args)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_AUTHOR_NAME", "Vmux Test")
        .env("GIT_AUTHOR_EMAIL", "test@vmux.ai")
        .env("GIT_COMMITTER_NAME", "Vmux Test")
        .env("GIT_COMMITTER_EMAIL", "test@vmux.ai")
        .status()
        .expect("git command");
    assert!(status.success(), "git {:?} failed", args);
}

fn init_repo() -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("tempdir");
    git(dir.path(), &["init", "-b", "main"]);
    git(dir.path(), &["config", "user.name", "Vmux Test"]);
    git(dir.path(), &["config", "user.email", "test@vmux.ai"]);
    fs::write(dir.path().join("tracked.txt"), "line one\nline two\n").unwrap();
    git(dir.path(), &["add", "tracked.txt"]);
    git(dir.path(), &["commit", "-qm", "initial commit"]);
    fs::write(dir.path().join("tracked.txt"), "line one\nline updated\n").unwrap();
    dir
}

fn grid_text(app: &mut App) -> String {
    let world = app.world_mut();
    let grid = world
        .query_filtered::<&CellGrid, With<TuiSession>>()
        .single(world)
        .expect("tui session grid");
    GridLayout::for_grid(grid).plain_text(grid)
}

fn wait_for_text(app: &mut App, needle: &str) -> String {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        app.update();
        let text = grid_text(app);
        if text.contains(needle) {
            return text;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for `{needle}` in grid:\n{text}"
        );
        thread::sleep(Duration::from_millis(5));
    }
}

const PERMISSIONS: &[&str] = &[
    PageReady::PERMISSION,
    GitUiState::PERMISSION,
    PageLocationUiState::PERMISSION,
    PageAddressUiState::PERMISSION,
    GitRepositoryRequest::PERMISSION,
    GitKeyRequest::PERMISSION,
    GitPanelSelectRequest::PERMISSION,
    GitShortcutHelpRequest::PERMISSION,
    GitFileSelectRequest::PERMISSION,
    GitBranchFileSelectRequest::PERMISSION,
    GitBranchCollectionSelectRequest::PERMISSION,
    GitBranchSelectRequest::PERMISSION,
    GitCommitSelectRequest::PERMISSION,
    GitStashSelectRequest::PERMISSION,
    GitCatalogNextRequest::PERMISSION,
    GitCatalogRetryRequest::PERMISSION,
    GitDiffNextRequest::PERMISSION,
    GitDiffRetryRequest::PERMISSION,
    GitStageRequest::PERMISSION,
    GitUnstageRequest::PERMISSION,
    GitDiscardRequest::PERMISSION,
    GitDiscardFileRequest::PERMISSION,
    GitCommitRequest::PERMISSION,
    GitCommitDraftRequest::PERMISSION,
    GitCommitSubmitRequest::PERMISSION,
    GitBranchPromptOpenRequest::PERMISSION,
    GitBranchPromptCloseRequest::PERMISSION,
    GitBranchDraftRequest::PERMISSION,
    GitBranchSubmitRequest::PERMISSION,
    GitHunkRequest::PERMISSION,
];

#[test]
fn git_tui_loads_switches_panels_stages_commits_confirms_discard_and_resizes() {
    let repo = init_repo();
    let page_url = BuiltGitPageUrl::from(repo.path()).0.expect("git url");

    let mut app = App::new();
    app.add_plugins((
        TimePlugin,
        vmux_feature::RegistryPlugin,
        vmux_job::JobsPlugin,
        TuiPlugin::headless(100, 24),
        GitTuiPlugin,
    ));
    let mut surface = UiSurface::new(GIT_PAGE_URL, "Git", PERMISSIONS).owning_subtree();
    surface.metadata.url = page_url.clone();
    let page = app
        .world_mut()
        .spawn((surface, PagePresented, TuiPage::new(GitTuiPage)))
        .id();

    app.world_mut().write_message(UiReceiveRaw::from_event(
        page,
        &page_url,
        (1, 1, 1),
        &GitRepositoryRequest::at(repo.path().to_string_lossy().into_owned()),
    ));

    let loaded = wait_for_text(&mut app, "tracked.txt");
    assert!(loaded.contains("main"), "expected branch in:\n{loaded}");
    let with_diff = wait_for_text(&mut app, "line updated");
    assert!(
        with_diff.contains("line two"),
        "expected diff in:\n{with_diff}"
    );

    app.world_mut()
        .write_message(TuiTerminalInput::Key(TuiKeyEvent::new(TuiKeyCode::Char(
            '?',
        ))));
    let help = wait_for_text(&mut app, "1-4 / Tab");
    assert!(help.contains("Space"), "expected shortcuts in:\n{help}");
    app.world_mut()
        .write_message(TuiTerminalInput::Key(TuiKeyEvent::new(TuiKeyCode::Esc)));
    app.update();
    app.update();
    assert!(!grid_text(&mut app).contains("1-4 / Tab"));

    app.world_mut()
        .write_message(TuiTerminalInput::Key(TuiKeyEvent::new(TuiKeyCode::Char(
            '3',
        ))));
    let commits = wait_for_text(&mut app, "initial commit");
    assert!(commits.contains("initial commit"));

    app.world_mut()
        .write_message(TuiTerminalInput::Key(TuiKeyEvent::new(TuiKeyCode::Char(
            '1',
        ))));
    let back_to_files = wait_for_text(&mut app, "tracked.txt");
    assert!(back_to_files.contains("tracked.txt"));

    app.world_mut()
        .write_message(TuiTerminalInput::Key(TuiKeyEvent::new(TuiKeyCode::Char(
            ' ',
        ))));
    let staged = wait_for_text(&mut app, "S tracked.txt");
    assert!(staged.contains("S tracked.txt"));

    app.world_mut()
        .write_message(TuiTerminalInput::Key(TuiKeyEvent::new(TuiKeyCode::Char(
            'c',
        ))));
    app.update();
    app.update();
    app.world_mut()
        .write_message(TuiTerminalInput::Paste("tui commit message".into()));
    app.update();
    app.world_mut()
        .write_message(TuiTerminalInput::Key(TuiKeyEvent::with_modifiers(
            TuiKeyCode::Enter,
            TuiKeyModifiers {
                ctrl: true,
                ..TuiKeyModifiers::default()
            },
        )));
    wait_for_text(&mut app, "committed");

    app.world_mut()
        .write_message(TuiTerminalInput::Key(TuiKeyEvent::new(TuiKeyCode::Char(
            '3',
        ))));
    let committed = wait_for_text(&mut app, "tui commit message");
    assert!(committed.contains("tui commit message"));

    fs::write(repo.path().join("tracked.txt"), "line one\ndirty change\n").unwrap();
    app.world_mut()
        .write_message(TuiTerminalInput::Key(TuiKeyEvent::new(TuiKeyCode::Char(
            '1',
        ))));
    app.world_mut().write_message(UiReceiveRaw::from_event(
        page,
        &page_url,
        (1, 1, 1),
        &GitRepositoryRequest::at(repo.path().to_string_lossy().into_owned()),
    ));
    wait_for_text(&mut app, "dirty change");

    app.world_mut()
        .write_message(TuiTerminalInput::Key(TuiKeyEvent::new(TuiKeyCode::Char(
            'x',
        ))));
    wait_for_text(&mut app, "Discard: tracked.txt");
    app.world_mut()
        .write_message(TuiTerminalInput::Key(TuiKeyEvent::new(TuiKeyCode::Esc)));
    for _ in 0..4 {
        app.update();
    }
    assert!(!grid_text(&mut app).contains("Discard: tracked.txt"));
    assert!(
        fs::read_to_string(repo.path().join("tracked.txt"))
            .unwrap()
            .contains("dirty change")
    );

    app.world_mut()
        .write_message(TuiTerminalInput::Key(TuiKeyEvent::new(TuiKeyCode::Char(
            'x',
        ))));
    wait_for_text(&mut app, "Discard: tracked.txt");
    app.world_mut()
        .write_message(TuiTerminalInput::Key(TuiKeyEvent::new(TuiKeyCode::Enter)));
    wait_for_text(&mut app, "clean");
    assert!(
        !std::fs::read_to_string(repo.path().join("tracked.txt"))
            .unwrap()
            .contains("dirty change")
    );

    app.world_mut()
        .write_message(TuiTerminalInput::Resize { cols: 72, rows: 18 });
    app.update();
    let world = app.world_mut();
    let grid = world
        .query_filtered::<&CellGrid, With<TuiSession>>()
        .single(world)
        .unwrap();
    assert_eq!((grid.cols, grid.rows), (72, 18));
}
