use crate::settings::{TerminalSettings, TerminalTheme};
use bevy::ecs::system::RunSystemOnce;
use bevy::prelude::*;
use vmux_api::protocol::{
    AgentCommandResult, AgentPayload, AgentRequest, AgentRequestId, ProcessId,
};
use vmux_api::terminal::CursorStyle;
use vmux_ecs::AgentPaneDirection;
use vmux_ecs::agent::{
    AgentCommandResponse, AgentReply, AgentRequestBlocked, AgentRequestInput, CommandOrigin,
};
use vmux_ecs::profile::ProjectsDirectory;
use vmux_layout::pane::{Pane, PaneSplit, SpawnCounter};
use vmux_layout::placement::PlaceStackRequest;
use vmux_space::WorkspaceCwd;

use super::super::dispatch::PendingRunAppender;
use super::super::dispatch::{AllocateRun, PreparedRun};
use super::super::targeting::{RunTerminalCandidate, RunTerminals};
use super::super::{
    AgentRun, AgentRunPlugin, AgentRunShell, AgentRunWithPlacementOverride, PlacementMode,
};
use super::{NativeSpawns, PlacementFixture, test_settings};
use crate::launch::TerminalLaunch;
use crate::{Terminal, TerminalContractPlugin, TerminalReinputRequest, TerminalStackSpawnRequest};

#[test]
fn same_frame_agent_input_uses_one_placed_stack_and_one_native_spawn() {
    let mut fixture = PlacementFixture::new();
    let first = fixture.request("printf first");
    let second = fixture.request("printf second");
    fixture.app.update();
    let spawns = fixture.app.world().resource::<NativeSpawns>().0.clone();
    assert_eq!(spawns.len(), 1);
    let (stack, request) = &spawns[0];
    assert_eq!(
        fixture.app.world().get::<ChildOf>(*stack).unwrap().parent(),
        request.pane
    );
    assert!(fixture.app.world().get::<Pane>(request.pane).is_some());
    assert!(fixture.app.world().get::<PaneSplit>(fixture.pane).is_some());
    let input = String::from_utf8(request.pending_input.clone().unwrap()).unwrap();
    assert!(input.contains("printf first"));
    assert!(input.contains("printf second"));
    assert_eq!(input.matches('\r').count(), 2);
    assert_eq!(
        vmux_path::PathIdentity::resolve(request.cwd.as_deref().unwrap()),
        vmux_path::PathIdentity::resolve(fixture.directory.path())
    );
    let replies = fixture
        .app
        .world_mut()
        .resource_mut::<Messages<AgentCommandResponse>>()
        .drain()
        .collect::<Vec<_>>();
    assert_eq!(replies.len(), 2);
    assert!(replies.iter().any(|reply| reply.request_id == first));
    assert!(replies.iter().any(|reply| reply.request_id == second));
    assert!(
        replies.iter().all(|reply| reply.result
            == AgentCommandResult::Text(request.process_id.unwrap().to_string()))
    );
}

#[test]
fn a_retired_agent_owner_refuses_placement_before_native_admission() {
    let mut fixture = PlacementFixture::new();
    let owner = fixture.owner;
    fixture
        .app
        .add_observer(move |_: On<PlaceStackRequest>, mut commands: Commands| {
            commands.entity(owner).try_despawn();
        });
    fixture.request("printf unstarted");
    fixture.app.update();
    assert!(fixture.app.world().resource::<NativeSpawns>().0.is_empty());
    assert!(fixture.app.world().get::<PaneSplit>(fixture.pane).is_none());
    let replies = fixture
        .app
        .world_mut()
        .resource_mut::<Messages<AgentCommandResponse>>()
        .drain()
        .collect::<Vec<_>>();
    assert_eq!(replies.len(), 1);
    assert!(matches!(replies[0].result, AgentCommandResult::Error(_)));
}

#[test]
fn a_prepared_run_with_a_retired_owner_replies_and_retires() {
    let mut fixture = PlacementFixture::new();
    let request_id = AgentRequestId::new();
    let operation = fixture
        .app
        .world_mut()
        .spawn((
            vmux_ecs::Operation::bundle("test.prepared-run").unwrap(),
            vmux_ecs::OperationRetained,
            PreparedRun {
                run: AgentRun {
                    anchor: Some(fixture.process),
                    command: "printf unstarted".into(),
                    direction: AgentPaneDirection::Right,
                    focus: false,
                    beside: None,
                    mode: PlacementMode::Auto,
                    terminal: None,
                    target: None,
                    done_marker: None,
                },
                anchor: fixture.process,
                reply: AgentReply::new(request_id),
                owner: fixture.owner,
                pane: fixture.pane,
                cwd: fixture.directory.path().to_path_buf(),
                focus: false,
            },
        ))
        .id();
    fixture.app.world_mut().despawn(fixture.owner);
    fixture.app.world_mut().trigger(AllocateRun { operation });
    fixture.app.world_mut().flush();
    assert!(fixture.app.world().get_entity(operation).is_err());
    assert!(fixture.app.world().resource::<NativeSpawns>().0.is_empty());
    assert!(fixture.app.world().get::<PaneSplit>(fixture.pane).is_none());
    let replies = fixture
        .app
        .world_mut()
        .resource_mut::<Messages<AgentCommandResponse>>()
        .drain()
        .collect::<Vec<_>>();
    assert_eq!(replies.len(), 1);
    assert_eq!(replies[0].request_id, request_id);
    assert!(matches!(replies[0].result, AgentCommandResult::Error(_)));
}

#[test]
fn agent_run_is_handled_by_the_terminal_feature() {
    let mut app = App::new();
    app.add_message::<AgentRequestInput>()
        .add_message::<AgentRequestBlocked>()
        .add_message::<AgentCommandResponse>()
        .add_message::<TerminalStackSpawnRequest>()
        .add_message::<TerminalReinputRequest>()
        .insert_resource(test_settings())
        .add_plugins((
            vmux_ecs::agent::AgentRequestDispatchPlugin,
            vmux_layout::placement::PlacementPlugin,
            AgentRunPlugin,
        ));
    let process_id = ProcessId::new();
    app.world_mut().spawn(SpawnCounter::default());
    app.world_mut().spawn((
        Terminal,
        process_id,
        TerminalLaunch {
            command: "/bin/zsh".to_string(),
            args: Vec::new(),
            cwd: std::env::temp_dir().to_string_lossy().into_owned(),
            env: Vec::new(),
        },
    ));
    app.update();
    let request_id = AgentRequestId::new();
    app.world_mut().write_message(AgentRequestInput {
        request_id,
        origin: CommandOrigin::User,
        request: AgentRequest::try_from(AgentPayload(&AgentRun {
            anchor: Some(ProcessId::new()),
            command: "pwd".to_string(),
            direction: AgentPaneDirection::Right,
            focus: false,
            beside: None,
            mode: PlacementMode::Auto,
            terminal: Some(process_id),
            target: None,
            done_marker: None,
        }))
        .unwrap(),
    });

    app.update();

    let reinputs = app
        .world_mut()
        .resource_mut::<Messages<TerminalReinputRequest>>()
        .drain()
        .collect::<Vec<_>>();
    assert_eq!(reinputs.len(), 1);
    assert_eq!(reinputs[0].process_id, process_id);
    assert!(String::from_utf8_lossy(&reinputs[0].data).contains("pwd"));
    let responses = app
        .world_mut()
        .resource_mut::<Messages<AgentCommandResponse>>()
        .drain()
        .collect::<Vec<_>>();
    assert_eq!(responses.len(), 1);
    assert_eq!(responses[0].request_id, request_id);
    assert_eq!(
        responses[0].result,
        AgentCommandResult::Text(process_id.to_string())
    );
}

#[test]
fn agent_run_resolves_layout_target_without_anchor() {
    let mut app = App::new();
    app.add_message::<AgentRequestInput>()
        .add_message::<AgentRequestBlocked>()
        .add_message::<AgentCommandResponse>()
        .add_message::<TerminalStackSpawnRequest>()
        .add_message::<TerminalReinputRequest>()
        .insert_resource(test_settings())
        .add_plugins((
            vmux_ecs::agent::AgentRequestDispatchPlugin,
            vmux_layout::placement::PlacementPlugin,
            AgentRunPlugin,
        ));
    app.world_mut().spawn(SpawnCounter::default());
    let space = app
        .world_mut()
        .spawn((
            vmux_layout::space::Space,
            vmux_layout::space::SpaceId("work".into()),
            Name::new("Work"),
            vmux_ecs::Active,
        ))
        .id();
    let tab = app
        .world_mut()
        .spawn((
            vmux_layout::tab::Tab {
                name: "dev".into(),
                startup_dir: None,
            },
            vmux_ecs::Active,
            ChildOf(space),
        ))
        .id();
    let pane = app.world_mut().spawn((Pane, ChildOf(tab))).id();
    let stack = app
        .world_mut()
        .spawn((vmux_layout::stack::Stack::default(), ChildOf(pane)))
        .id();
    let process_id = ProcessId::new();
    app.world_mut().spawn((
        Terminal,
        process_id,
        TerminalLaunch {
            command: "/bin/zsh".to_string(),
            args: Vec::new(),
            cwd: std::env::temp_dir().to_string_lossy().into_owned(),
            env: Vec::new(),
        },
        ChildOf(stack),
    ));
    app.update();

    let request_id = AgentRequestId::new();
    app.world_mut().write_message(AgentRequestInput {
        request_id,
        origin: CommandOrigin::User,
        request: AgentRequest::try_from(AgentPayload(&AgentRun {
            anchor: None,
            command: "echo ok".to_string(),
            direction: AgentPaneDirection::Right,
            focus: false,
            beside: None,
            mode: PlacementMode::Auto,
            terminal: None,
            target: Some("Work:dev.0".to_string()),
            done_marker: None,
        }))
        .unwrap(),
    });
    app.update();

    let reinputs: Vec<_> = app
        .world_mut()
        .resource_mut::<Messages<TerminalReinputRequest>>()
        .drain()
        .collect();
    assert_eq!(reinputs.len(), 1);
    assert_eq!(reinputs[0].process_id, process_id);
}

#[test]
fn run_terminal_cwd_prefers_tab_dir() {
    let tab_dir = std::env::temp_dir().join(format!("vmux-tab-cwd-{}", std::process::id()));
    let agent_dir = std::env::temp_dir().join(format!("vmux-agent-cwd-{}", std::process::id()));
    std::fs::create_dir_all(&tab_dir).unwrap();
    std::fs::create_dir_all(&agent_dir).unwrap();
    let canonical_tab_dir = tab_dir.canonicalize().unwrap();
    assert_eq!(
        WorkspaceCwd::resolve(
            Some(tab_dir.to_string_lossy().as_ref()),
            Some(agent_dir.to_string_lossy().as_ref()),
        )
        .unwrap(),
        canonical_tab_dir
    );
    let _ = std::fs::remove_dir_all(&agent_dir);
    let _ = std::fs::remove_dir_all(&tab_dir);
}

#[test]
fn projects_directory_is_created_and_contains_only_its_tree() {
    let root = tempfile::tempdir().unwrap();
    let projects = ProjectsDirectory::ensure_at(root.path().join("projects")).unwrap();

    assert!(projects.contains(&projects.path().join("github.com/vmux-ai/vmux")));
    assert!(!projects.contains(root.path()));
    assert!(std::path::PathBuf::from(projects).is_dir());
}

#[test]
fn run_terminal_launch_must_match_rebound_cwd_for_reuse() {
    let current = std::env::temp_dir().join(format!("vmux-current-cwd-{}", std::process::id()));
    let stale = std::env::temp_dir().join(format!("vmux-stale-cwd-{}", std::process::id()));
    std::fs::create_dir_all(&current).unwrap();
    std::fs::create_dir_all(&stale).unwrap();
    assert!(RunTerminalCandidate::launch_matches_cwd(
        current.to_string_lossy().as_ref(),
        &current,
    ));
    assert!(!RunTerminalCandidate::launch_matches_cwd(
        stale.to_string_lossy().as_ref(),
        &current,
    ));
    let _ = std::fs::remove_dir_all(&stale);
    let _ = std::fs::remove_dir_all(&current);
}

#[test]
fn run_terminal_cwd_inherits_agent_launch_dir() {
    let dir = std::env::temp_dir().join(format!("vmux-run-cwd-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let got = WorkspaceCwd::resolve(None, Some(&dir.to_string_lossy())).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(got, dir);
}

#[test]
fn run_terminal_cwd_requires_tab_or_agent_workspace() {
    assert!(WorkspaceCwd::resolve(None, Some("")).is_err());
    assert!(WorkspaceCwd::resolve(None, None).is_err());
}

#[test]
fn run_terminal_cwd_rejects_invalid_stored_tab_directory() {
    let agent_dir = std::env::temp_dir();

    assert!(
        WorkspaceCwd::resolve(Some("/no/such/vmux-tab-workspace"), agent_dir.to_str()).is_err()
    );
}

#[test]
fn run_terminal_cwd_rejects_relative_stored_tab_directory() {
    assert!(WorkspaceCwd::resolve(Some("."), None).is_err());
}

#[test]
fn only_the_first_command_in_a_terminal_sets_the_pager() {
    let primed = AgentRunShell("/opt/homebrew/bin/nu").command_with_marker("ls", "abc", true);
    let later = AgentRunShell("/opt/homebrew/bin/nu").command_with_marker("ls", "abc", false);

    assert!(primed.starts_with("$env.GIT_PAGER"), "got: {primed}");
    assert!(
        later.starts_with("$env.LAST_EXIT_CODE = 0; let __vmux_status = try { ls;"),
        "the shell keeps its environment between commands, so repeating the assignment only \
         buries the command the reader is looking at: {later}"
    );
    assert!(later.contains("]6973;abc;"), "got: {later}");
}

#[test]
fn command_with_marker_is_shell_aware() {
    assert_eq!(
        AgentRunShell("/opt/homebrew/bin/nu").command_with_marker("ls", "abc", true),
        "$env.GIT_PAGER = \"cat\"; $env.PAGER = \"cat\"; $env.LESS = \"FRX\"; $env.LAST_EXIT_CODE = 0; let __vmux_status = try { ls; $env.LAST_EXIT_CODE } catch {|error| $error.exit_code? | default 1 }; print -rn $\"\\u{1b}]6973;abc;($__vmux_status)\\u{7}\""
    );
    assert_eq!(
        AgentRunShell("/usr/local/bin/fish").command_with_marker("ls", "abc", true),
        "set -gx GIT_PAGER cat; set -gx PAGER cat; set -gx LESS FRX; ls; set __vmux_status $status; printf '\\033]6973;abc;%s\\007' $__vmux_status"
    );
    assert_eq!(
        AgentRunShell("/bin/zsh").command_with_marker("ls", "abc", true),
        "export GIT_PAGER=cat PAGER=cat LESS=FRX; ls; __vmux_status=\"$?\"; printf '\\033]6973;abc;%s\\007' \"$__vmux_status\""
    );
    assert_eq!(
        AgentRunShell("/usr/bin/xonsh").command_with_marker("ls", "abc", true),
        "export GIT_PAGER=cat PAGER=cat LESS=FRX; ls; __vmux_status=\"$?\"; printf '\\033]6973;abc;%s\\007' \"$__vmux_status\""
    );
}

#[test]
fn run_command_line_noop_when_token_absent() {
    assert_eq!(
        AgentRunShell("/bin/zsh").format_line("ls -la", None, true),
        "ls -la"
    );
}

#[test]
fn run_command_line_embeds_marker_when_token_present() {
    let out = AgentRunShell("/bin/zsh").format_line("ls -la", Some("tok9"), true);
    assert!(out.contains("ls -la"), "got: {out}");
    assert!(out.contains("]6973;tok9;"), "got: {out}");
    assert!(
        !out.contains("__VMUX_DONE_"),
        "marker must be invisible: {out}"
    );
}

#[test]
fn new_agent_run_terminal_uses_configured_shell_for_launch_and_input() {
    let settings = TerminalSettings {
        default_theme: "default".to_string(),
        themes: vec![TerminalTheme {
            name: "default".to_string(),
            color_scheme: "catppuccin-mocha".to_string(),
            font_family: "JetBrainsMono Nerd Font".to_string(),
            font_size: 14.0,
            line_height: 1.2,
            padding: 4.0,
            cursor_style: CursorStyle::Block,
            cursor_blink: true,
            shell: "/opt/homebrew/bin/nu".to_string(),
        }],
        ..Default::default()
    };

    let (shell, input) = AgentRunShell::for_new_terminal(&settings, "cd /tmp", Some("tok9"));

    assert_eq!(shell.as_str(), "/opt/homebrew/bin/nu");
    let input = String::from_utf8(input).unwrap();
    assert!(
        input.contains("cd /tmp; $env.LAST_EXIT_CODE"),
        "got: {input}"
    );
    assert!(input.contains("]6973;tok9;"), "got: {input}");
    assert!(input.ends_with('\r'));
    assert_eq!(input.matches('\r').count(), 1);
    assert!(!input.contains("export GIT_PAGER"), "got: {input}");
}

#[test]
fn nushell_marker_shares_one_submission_with_a_stdin_command() {
    let line = AgentRunShell("/opt/homebrew/bin/nu").command_with_marker("input", "tok", false);

    assert_eq!(line.matches('\r').count(), 0);
    assert!(line.contains("try { input; $env.LAST_EXIT_CODE }"));
    assert!(line.ends_with("($__vmux_status)\\u{7}\""));
}

#[test]
fn new_agent_run_terminal_rejects_missing_configured_shell() {
    let shell = "/definitely/missing/vmux-terminal-shell";

    assert_eq!(
        AgentRunShell(shell).validate(),
        Err(format!(
            "terminal shell not found or not executable: {shell}"
        ))
    );
}

#[test]
fn existing_agent_run_terminal_uses_launch_shell_for_input() {
    let launch = TerminalLaunch {
        command: "/usr/local/bin/fish".to_string(),
        args: vec![],
        cwd: String::new(),
        env: vec![],
    };

    let input = AgentRunShell(&launch.command).format_input("pwd", Some("tok2"), true);
    let input = String::from_utf8(input).unwrap();

    assert!(input.contains("set __vmux_status $status"), "got: {input}");
    assert!(input.contains("]6973;tok2;"), "got: {input}");
    assert!(input.ends_with('\r'));
}

#[test]
fn explicit_run_terminal_errors_distinguish_missing_page_and_launch() {
    let mut app = App::new();
    let terminal_pid = ProcessId::new();
    let missing_pid = ProcessId::new();
    app.world_mut().spawn((Terminal, terminal_pid));

    let (missing_page, missing_launch) = app
        .world_mut()
        .run_system_once(move |terminals: RunTerminals| {
            (
                terminals.launch(missing_pid).unwrap_err(),
                terminals.launch(terminal_pid).unwrap_err(),
            )
        })
        .unwrap();

    assert_eq!(
        missing_page,
        format!("run.terminal page not found: {missing_pid}")
    );
    assert_eq!(
        missing_launch,
        format!("run terminal launch not found: {terminal_pid}")
    );
}

#[test]
fn existing_agent_run_terminal_routes_input_through_terminal_queue() {
    let process_id = ProcessId::new();
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, TerminalContractPlugin));
    let launch = TerminalLaunch {
        command: "/usr/local/bin/fish".to_string(),
        args: vec![],
        cwd: String::new(),
        env: vec![],
    };
    app.world_mut().write_message(AgentRunShell::reinput(
        process_id,
        &launch,
        "pwd",
        Some("tok4"),
        false,
    ));

    let captured = app
        .world_mut()
        .resource_mut::<Messages<TerminalReinputRequest>>()
        .drain()
        .collect::<Vec<_>>();
    assert_eq!(captured.len(), 1);
    assert_eq!(captured[0].process_id, process_id);
    let input = String::from_utf8(captured[0].data.clone()).unwrap();

    assert!(input.contains("set __vmux_status $status"), "got: {input}");
    assert!(input.contains("]6973;tok4;"), "got: {input}");
    assert!(input.ends_with('\r'));
}

#[test]
fn pending_run_terminal_spawn_uses_selected_shell() {
    let terminal = ProcessId::new();
    let pane = Entity::from_bits(20);
    let mut terminal_spawns = [TerminalStackSpawnRequest {
        pane,
        cwd: Some(std::env::temp_dir()),
        shell: Some("/opt/homebrew/bin/nu".to_string()),
        agent_run: true,
        pending_input: Some(b"one\r".to_vec()),
        process_id: Some(terminal),
        activate: false,
    }];

    let picked = PendingRunAppender::append_pending_input(
        &mut terminal_spawns[0],
        &std::env::temp_dir(),
        "pwd",
        Some("tok2"),
    );

    assert_eq!(picked, Some(terminal));
    let input = String::from_utf8(terminal_spawns[0].pending_input.clone().unwrap()).unwrap();
    assert!(
        input.starts_with("one\r$env.LAST_EXIT_CODE = 0; let __vmux_status"),
        "got: {input}"
    );
    assert_eq!(input.matches('\r').count(), 2);
    assert!(input.contains("print -rn"), "got: {input}");
    assert!(input.contains("]6973;tok2;"), "got: {input}");
    assert_eq!(terminal_spawns.len(), 1);
}

#[test]
fn pending_run_terminal_spawn_rejects_changed_cwd() {
    let old_cwd = std::env::temp_dir().join(format!("vmux-old-cwd-{}", std::process::id()));
    let new_cwd = std::env::temp_dir().join(format!("vmux-new-cwd-{}", std::process::id()));
    std::fs::create_dir_all(&old_cwd).unwrap();
    std::fs::create_dir_all(&new_cwd).unwrap();
    let terminal = ProcessId::new();
    let mut terminal_spawns = [TerminalStackSpawnRequest {
        pane: Entity::from_bits(20),
        cwd: Some(old_cwd.clone()),
        shell: Some("/opt/homebrew/bin/nu".to_string()),
        agent_run: true,
        pending_input: Some(b"one\r".to_vec()),
        process_id: Some(terminal),
        activate: false,
    }];

    let picked = PendingRunAppender::append_pending_input(
        &mut terminal_spawns[0],
        &new_cwd,
        "pwd",
        Some("tok2"),
    );

    let _ = std::fs::remove_dir_all(&old_cwd);
    let _ = std::fs::remove_dir_all(&new_cwd);
    assert_eq!(picked, None);
    assert_eq!(
        terminal_spawns[0].pending_input.as_deref(),
        Some(&b"one\r"[..])
    );
}

#[test]
fn run_placement_policy_rejects_override_by_default() {
    let mut fixture = PlacementFixture::new();
    let request_id = AgentRequestId::new();
    fixture.app.world_mut().write_message(AgentRequestInput {
        request_id,
        origin: CommandOrigin::User,
        request: AgentRequest::try_from(AgentPayload(&AgentRunWithPlacementOverride(AgentRun {
            anchor: Some(fixture.process),
            command: "pwd".into(),
            direction: AgentPaneDirection::Right,
            focus: false,
            beside: None,
            mode: PlacementMode::Auto,
            terminal: None,
            target: None,
            done_marker: None,
        })))
        .unwrap(),
    });
    fixture.app.update();
    let replies = fixture
        .app
        .world_mut()
        .resource_mut::<Messages<AgentCommandResponse>>()
        .drain()
        .collect::<Vec<_>>();
    assert_eq!(replies.len(), 1);
    assert_eq!(replies[0].request_id, request_id);
    assert_eq!(
        replies[0].result,
        AgentCommandResult::Error(
            "run placement overrides are disabled; omit mode, direction, and beside and retry"
                .into()
        )
    );
}

#[test]
fn run_placement_policy_allows_bare_run() {
    let run = AgentRun {
        anchor: Some(ProcessId::new()),
        command: "pwd".into(),
        direction: AgentPaneDirection::Right,
        focus: false,
        beside: None,
        mode: PlacementMode::Auto,
        terminal: None,
        target: None,
        done_marker: None,
    };
    assert_eq!(run.validate_placement(false, false), Ok(()));
}

#[test]
fn run_placement_policy_honors_user_opt_out() {
    let run = AgentRun {
        anchor: Some(ProcessId::new()),
        command: "pwd".into(),
        direction: AgentPaneDirection::Bottom,
        focus: false,
        beside: None,
        mode: PlacementMode::Split,
        terminal: None,
        target: None,
        done_marker: None,
    };
    assert_eq!(run.validate_placement(true, true), Ok(()));
}

#[test]
fn command_with_marker_handles_trailing_semicolon_and_comment() {
    let token = "tok42";
    let expected = format!("\x1b]{};{token};0\x07", vmux_api::service::RUN_OSC);
    for command in ["echo hi;", "true # trailing comment"] {
        let script = AgentRunShell("/bin/sh").command_with_marker(command, token, false);
        #[cfg(unix)]
        {
            let output = std::process::Command::new("/bin/sh")
                .arg("-c")
                .arg(&script)
                .output()
                .unwrap();
            assert!(output.status.success(), "{script:?}");
            let stdout = String::from_utf8_lossy(&output.stdout);
            assert!(stdout.contains(&expected), "stdout={stdout:?}");
        }
    }
    let fish = AgentRunShell("/usr/bin/fish").command_with_marker("true # note", token, false);
    assert!(fish.contains("true # note\nset __vmux_status $status"));
    let nu = AgentRunShell("/opt/homebrew/bin/nu").command_with_marker("echo hi;", token, false);
    assert!(nu.contains("try { echo hi; $env.LAST_EXIT_CODE }"));
    let nu_comment =
        AgentRunShell("/opt/homebrew/bin/nu").command_with_marker("true # note", token, false);
    assert!(nu_comment.contains("try { true # note\n$env.LAST_EXIT_CODE }"));
}
