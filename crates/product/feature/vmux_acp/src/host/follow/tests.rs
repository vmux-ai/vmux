use std::fs;
use std::process::Command;

use super::*;
use crate::host::event::AgentRequestInput;
use crate::host::test_support::test_settings;
use vmux_api::protocol::{AgentFileSearch, AgentFileTouched, AgentRequestId, ProcessId};
use vmux_api::protocol::{AgentPayload, AgentRequest, FileSearchMatch};
use vmux_contract::layout::LayoutContractPlugin;
use vmux_contract::layout::pane::{Pane, PaneSplit, PaneSplitDirection};
use vmux_contract::layout::stack::StackBundle;
use vmux_contract::layout::tab::Tab;
use vmux_ecs::PageMetadata;
use vmux_git::DiffSource;

struct TestRepo(tempfile::TempDir);

impl TestRepo {
    fn new(name: &str) -> Self {
        let prefix = format!("vmux-agent-{name}-");
        let directory = tempfile::Builder::new().prefix(&prefix).tempdir().unwrap();
        let repo = Self(directory);
        repo.git(&["init", "-q", "-b", "main"]);
        repo.git(&["config", "user.email", "t@example.com"]);
        repo.git(&["config", "user.name", "Test"]);
        repo.git(&["config", "commit.gpgsign", "false"]);
        fs::write(repo.path().join("seed.txt"), "seed\n").unwrap();
        repo.git(&["add", "seed.txt"]);
        repo.git(&["commit", "-qm", "init"]);
        repo
    }

    fn path(&self) -> &Path {
        self.0.path()
    }

    fn git(&self, args: &[&str]) {
        let status = Command::new("git")
            .current_dir(self.path())
            .args(args)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_SYSTEM", "/dev/null")
            .env_remove("GIT_DIR")
            .env_remove("GIT_WORK_TREE")
            .status()
            .unwrap();
        assert!(status.success());
    }
}

#[test]
fn workspace_prerequisites_compose_with_command_dispatch_and_file_follow() {
    let mut app = App::new();
    app.add_plugins((
        (
            bevy_app::TaskPoolPlugin::default(),
            bevy_time::TimePlugin,
            vmux_ecs::OperationPlugin,
            vmux_contract::agent::AgentRequestDispatchPlugin,
        ),
        super::super::command::CommandPlugin,
        FollowPlugin,
    ));
    let mut schedule = app
        .world_mut()
        .resource_mut::<bevy_ecs::schedule::Schedules>()
        .remove(Update)
        .unwrap();
    schedule.initialize(app.world_mut()).unwrap();
}

#[vmux_api::agent]
struct AgentRunProbe {
    anchor: ProcessId,
}

#[test]
fn file_touch_url_builds_goto_fragment() {
    assert_eq!(
        FileUrl::from_path(Path::new("/a/b.rs"), None, None, None,),
        "file:///a/b.rs"
    );
    assert_eq!(
        FileUrl::from_path(Path::new("/a/b.rs"), Some(10), None, None,),
        "file:///a/b.rs#L10"
    );
    assert_eq!(
        FileUrl::from_path(Path::new("/a/b.rs"), Some(10), Some(5), Some(12),),
        "file:///a/b.rs#L10:5-12"
    );
}

pub(crate) fn file_touch_test_app() -> App {
    let mut app = App::new();
    app.add_plugins((
        (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
        LayoutContractPlugin,
    ))
    .add_message::<FileViewModeRequest>()
    .add_message::<GlobalSearchRequest>()
    .add_message::<AgentRequestInput>()
    .add_message::<PageOpenRequest>()
    .add_plugins((
        vmux_contract::agent::AgentRequestDispatchPlugin,
        FollowPlugin,
    ));
    app.world_mut().spawn(test_settings());
    app
}

pub(crate) fn spawn_file_touch_layout(
    app: &mut App,
    old_url: &str,
    dirty: bool,
) -> (ProcessId, Entity) {
    let tab = app.world_mut().spawn(Tab::default()).id();
    let agent_pane = app.world_mut().spawn((Pane, ChildOf(tab))).id();
    let agent_stack = app
        .world_mut()
        .spawn((StackBundle::default(), ChildOf(agent_pane)))
        .id();
    let anchor = ProcessId::default();
    app.world_mut().spawn((anchor, ChildOf(agent_stack)));
    let file_pane = app.world_mut().spawn((Pane, ChildOf(tab))).id();
    let file_stack = app
        .world_mut()
        .spawn((StackBundle::default(), ChildOf(file_pane)))
        .id();
    app.world_mut().spawn((
        PageMetadata {
            url: old_url.to_string(),
            ..Default::default()
        },
        DiffSource {
            dirty,
            ..Default::default()
        },
        ChildOf(file_stack),
    ));
    (anchor, file_stack)
}

pub(crate) fn send_file_touch(app: &mut App, anchor: ProcessId, path: &str, kind: FileTouchKind) {
    app.world_mut()
        .resource_mut::<Messages<AgentRequestInput>>()
        .write(AgentRequestInput {
            request_id: AgentRequestId::new(),
            origin: CommandOrigin::Agent {
                sid: None,
                anchor: Some(anchor),
            },
            request: AgentRequest::try_from(AgentPayload(&AgentFileTouched {
                anchor,
                path: path.to_string(),
                line: None,
                col: None,
                end_col: None,
                kind,
            }))
            .unwrap(),
        });
}

pub(crate) fn send_file_read(app: &mut App, anchor: ProcessId, path: &str) {
    send_file_touch(app, anchor, path, FileTouchKind::Read);
}

pub(crate) fn send_file_edit(app: &mut App, anchor: ProcessId, path: &str) {
    send_file_touch(app, anchor, path, FileTouchKind::Edit);
}

#[test]
fn file_read_replaces_clean_follow_stack() {
    let mut app = file_touch_test_app();
    let (anchor, file_stack) = spawn_file_touch_layout(&mut app, "file:///repo/old.rs", false);
    send_file_read(&mut app, anchor, "/repo/new.rs");

    app.update();

    let opens: Vec<_> = app
        .world_mut()
        .resource_mut::<Messages<PageOpenRequest>>()
        .drain()
        .collect();
    assert_eq!(opens.len(), 1);
    assert!(matches!(
        opens[0].target,
        PageOpenTarget::Stack(stack) if stack == file_stack
    ));
    assert_eq!(opens[0].url, "file:///repo/new.rs");
    let beside = app
        .world_mut()
        .resource_mut::<Messages<OpenBesideRequest>>()
        .drain()
        .count();
    assert_eq!(beside, 0);
}

#[test]
fn file_read_replaces_clean_follow_stack_across_nested_split() {
    let mut app = file_touch_test_app();
    let tab = app.world_mut().spawn(Tab::default()).id();
    let root = app
        .world_mut()
        .spawn((
            Pane,
            PaneSplit {
                direction: PaneSplitDirection::Row,
            },
            ChildOf(tab),
        ))
        .id();
    let agent_pane = app.world_mut().spawn((Pane, ChildOf(root))).id();
    let agent_stack = app
        .world_mut()
        .spawn((StackBundle::default(), ChildOf(agent_pane)))
        .id();
    let anchor = ProcessId::default();
    app.world_mut().spawn((anchor, ChildOf(agent_stack)));
    let nested = app
        .world_mut()
        .spawn((
            Pane,
            PaneSplit {
                direction: PaneSplitDirection::Column,
            },
            ChildOf(root),
        ))
        .id();
    app.world_mut().spawn((Pane, ChildOf(nested)));
    let file_pane = app.world_mut().spawn((Pane, ChildOf(nested))).id();
    let file_stack = app
        .world_mut()
        .spawn((StackBundle::default(), ChildOf(file_pane)))
        .id();
    app.world_mut().spawn((
        PageMetadata {
            url: "file:///repo/old.rs".into(),
            ..Default::default()
        },
        DiffSource::default(),
        ChildOf(file_stack),
    ));
    send_file_read(&mut app, anchor, "/repo/new.rs");

    app.update();

    let opens: Vec<_> = app
        .world_mut()
        .resource_mut::<Messages<PageOpenRequest>>()
        .drain()
        .collect();
    assert_eq!(opens.len(), 1);
    assert!(matches!(
        opens[0].target,
        PageOpenTarget::Stack(stack) if stack == file_stack
    ));
    assert_eq!(opens[0].url, "file:///repo/new.rs");
}

#[test]
fn file_search_forwards_results_to_editor() {
    let mut app = App::new();
    app.add_plugins((bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin))
        .add_message::<FileViewModeRequest>()
        .add_message::<GlobalSearchRequest>()
        .add_message::<AgentRequestInput>()
        .add_plugins((
            vmux_contract::agent::AgentRequestDispatchPlugin,
            FollowPlugin,
        ));
    app.world_mut().spawn(test_settings());
    let anchor = ProcessId::default();
    app.world_mut()
        .resource_mut::<Messages<AgentRequestInput>>()
        .write(AgentRequestInput {
            request_id: AgentRequestId::new(),
            origin: CommandOrigin::Agent {
                sid: None,
                anchor: Some(anchor),
            },
            request: AgentRequest::try_from(AgentPayload(&AgentFileSearch {
                anchor,
                root: "/repo".into(),
                query: "needle".into(),
                matches: vec![
                    FileSearchMatch {
                        path: "/repo/src/main.rs".into(),
                        line: 9,
                        col: 4,
                        end_col: 10,
                        preview: "let needle = true;".into(),
                    },
                    FileSearchMatch {
                        path: "/repo/src/lib.rs".into(),
                        line: 2,
                        col: 0,
                        end_col: 6,
                        preview: "needle".into(),
                    },
                    FileSearchMatch {
                        path: "/repo/src/main.rs".into(),
                        line: 21,
                        col: 8,
                        end_col: 14,
                        preview: "    needle();".into(),
                    },
                ],
            }))
            .unwrap(),
        });

    app.update();

    let requests: Vec<_> = app
        .world_mut()
        .resource_mut::<Messages<GlobalSearchRequest>>()
        .drain()
        .collect();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].target_path, PathBuf::from("/repo/src/main.rs"));
    assert_eq!(requests[0].query, "needle");
    let files = &requests[0].files;
    assert_eq!(files.len(), 2);
    assert_eq!(files[0].path, "/repo/src/main.rs");
    assert_eq!(files[1].path, "/repo/src/lib.rs");
    let lines: Vec<u32> = files[0].matches.iter().map(|hit| hit.line).collect();
    assert_eq!(lines, vec![9, 21]);
    assert_eq!(files[1].matches.len(), 1);
}

#[test]
fn same_frame_file_reads_replace_once_with_last_touch() {
    let mut app = file_touch_test_app();
    let (anchor, file_stack) = spawn_file_touch_layout(&mut app, "file:///repo/old.rs", false);
    send_file_read(&mut app, anchor, "/repo/first.rs");
    send_file_read(&mut app, anchor, "/repo/second.rs");
    send_file_read(&mut app, anchor, "/repo/first.rs");

    app.update();

    let opens: Vec<_> = app
        .world_mut()
        .resource_mut::<Messages<PageOpenRequest>>()
        .drain()
        .collect();
    assert_eq!(opens.len(), 1);
    assert!(matches!(
        opens[0].target,
        PageOpenTarget::Stack(stack) if stack == file_stack
    ));
    assert_eq!(opens[0].url, "file:///repo/first.rs");
    let view_modes = app
        .world_mut()
        .resource_mut::<Messages<FileViewModeRequest>>()
        .drain()
        .count();
    assert_eq!(view_modes, 0);
}

#[test]
fn same_frame_file_edits_open_each_distinct_file_as_tabs() {
    let mut app = file_touch_test_app();
    let (anchor, _) = spawn_file_touch_layout(&mut app, "file:///repo/old.rs", false);
    send_file_edit(&mut app, anchor, "/repo/first.rs");
    send_file_edit(&mut app, anchor, "/repo/second.rs");
    send_file_edit(&mut app, anchor, "/repo/first.rs");

    app.update();

    let opens = app
        .world_mut()
        .resource_mut::<Messages<PageOpenRequest>>()
        .drain()
        .count();
    assert_eq!(opens, 0);
    let beside: Vec<_> = app
        .world_mut()
        .resource_mut::<Messages<OpenBesideRequest>>()
        .drain()
        .collect();
    assert_eq!(beside.len(), 2);
    assert_eq!(beside[0].url, "file:///repo/first.rs");
    assert_eq!(beside[1].url, "file:///repo/second.rs");
    let view_modes: Vec<_> = app
        .world_mut()
        .resource_mut::<Messages<FileViewModeRequest>>()
        .drain()
        .collect();
    assert_eq!(view_modes, vec![FileViewModeRequest(FileViewMode::Diff)]);
}

#[test]
fn file_read_preserves_dirty_follow_stack() {
    let mut app = file_touch_test_app();
    let (anchor, _) = spawn_file_touch_layout(&mut app, "file:///repo/old.rs", true);
    send_file_read(&mut app, anchor, "/repo/new.rs");

    app.update();

    let opens = app
        .world_mut()
        .resource_mut::<Messages<PageOpenRequest>>()
        .drain()
        .count();
    assert_eq!(opens, 0);
    let beside: Vec<_> = app
        .world_mut()
        .resource_mut::<Messages<OpenBesideRequest>>()
        .drain()
        .collect();
    assert_eq!(beside.len(), 1);
    assert_eq!(beside[0].url, "file:///repo/new.rs");
}

#[test]
fn file_read_does_not_reload_matching_dirty_page() {
    let mut app = file_touch_test_app();
    let (anchor, _) = spawn_file_touch_layout(&mut app, "file:///repo/current.rs", true);
    send_file_read(&mut app, anchor, "/repo/current.rs");

    app.update();

    let opens = app
        .world_mut()
        .resource_mut::<Messages<PageOpenRequest>>()
        .drain()
        .count();
    let beside = app
        .world_mut()
        .resource_mut::<Messages<OpenBesideRequest>>()
        .drain()
        .count();
    assert_eq!((opens, beside), (0, 0));
}

#[test]
fn skill_file_read_does_not_open_follow_pane() {
    let mut app = App::new();
    app.add_plugins((
        (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
        LayoutContractPlugin,
    ))
    .add_message::<FileViewModeRequest>()
    .add_message::<GlobalSearchRequest>()
    .add_message::<AgentRequestInput>()
    .add_message::<PageOpenRequest>()
    .add_plugins((
        vmux_contract::agent::AgentRequestDispatchPlugin,
        FollowPlugin,
    ));
    app.world_mut().spawn(test_settings());

    let tab = app.world_mut().spawn(Tab::default()).id();
    let pane = app.world_mut().spawn((Pane, ChildOf(tab))).id();
    let stack = app
        .world_mut()
        .spawn((StackBundle::default(), ChildOf(pane)))
        .id();
    let anchor = ProcessId::default();
    app.world_mut().spawn((anchor, ChildOf(stack)));

    app.world_mut()
        .resource_mut::<Messages<AgentRequestInput>>()
        .write(AgentRequestInput {
            request_id: AgentRequestId::new(),
            origin: CommandOrigin::Agent {
                sid: None,
                anchor: Some(anchor),
            },
            request: AgentRequest::try_from(AgentPayload(&AgentFileTouched {
                anchor,
                path: "/Users/me/.agents/skills/caveman/SKILL.md".into(),
                line: None,
                col: None,
                end_col: None,
                kind: FileTouchKind::Read,
            }))
            .unwrap(),
        });

    app.update();

    let previews = app.world().resource::<Messages<OpenBesideRequest>>();
    let mut preview_cursor = previews.get_cursor();
    assert_eq!(preview_cursor.read(previews).count(), 0);
    let observations = app.world().resource::<Messages<TabDirectoryObserved>>();
    let mut observation_cursor = observations.get_cursor();
    assert_eq!(observation_cursor.read(observations).count(), 0);
}

#[test]
fn file_touch_emits_tab_directory_observation_when_file_follow_is_disabled() {
    let mut settings = test_settings();
    settings.follow_files = false;
    let mut app = App::new();
    app.add_plugins((
        (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
        LayoutContractPlugin,
    ))
    .add_message::<FileViewModeRequest>()
    .add_message::<GlobalSearchRequest>()
    .add_message::<AgentRequestInput>()
    .add_message::<PageOpenRequest>()
    .add_plugins((
        vmux_contract::agent::AgentRequestDispatchPlugin,
        FollowPlugin,
    ));
    app.world_mut().spawn(settings);

    let tab = app.world_mut().spawn(Tab::default()).id();
    let pane = app.world_mut().spawn((Pane, ChildOf(tab))).id();
    let stack = app
        .world_mut()
        .spawn((StackBundle::default(), ChildOf(pane)))
        .id();
    let anchor = ProcessId::default();
    app.world_mut().spawn((anchor, ChildOf(stack)));
    let path = std::env::temp_dir().join("vmux-observed-file.rs");

    app.world_mut()
        .resource_mut::<Messages<AgentRequestInput>>()
        .write(AgentRequestInput {
            request_id: AgentRequestId::new(),
            origin: CommandOrigin::Agent {
                sid: None,
                anchor: Some(anchor),
            },
            request: AgentRequest::try_from(AgentPayload(&AgentFileTouched {
                anchor,
                path: path.to_string_lossy().into_owned(),
                line: None,
                col: None,
                end_col: None,
                kind: FileTouchKind::Read,
            }))
            .unwrap(),
        });

    app.update();

    let messages = app.world().resource::<Messages<TabDirectoryObserved>>();
    let mut cursor = messages.get_cursor();
    let observations: Vec<_> = cursor.read(messages).cloned().collect();
    assert_eq!(
        observations,
        vec![TabDirectoryObserved {
            tab,
            path,
            kind: TabDirectoryObservationKind::Read,
        }]
    );
    let previews = app.world().resource::<Messages<OpenBesideRequest>>();
    let mut preview_cursor = previews.get_cursor();
    assert_eq!(
        preview_cursor.read(previews).count(),
        0,
        "file-follow setting still controls preview panes"
    );
}

#[test]
fn file_touch_rejects_command_anchor_mismatched_with_origin() {
    let mut settings = test_settings();
    settings.follow_files = false;
    let mut app = App::new();
    app.add_plugins((
        (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
        LayoutContractPlugin,
    ))
    .add_message::<FileViewModeRequest>()
    .add_message::<GlobalSearchRequest>()
    .add_message::<AgentRequestInput>()
    .add_message::<PageOpenRequest>()
    .add_plugins((
        vmux_contract::agent::AgentRequestDispatchPlugin,
        FollowPlugin,
    ));
    app.world_mut().spawn(settings);

    let tab = app.world_mut().spawn(Tab::default()).id();
    let pane = app.world_mut().spawn((Pane, ChildOf(tab))).id();
    let stack = app
        .world_mut()
        .spawn((StackBundle::default(), ChildOf(pane)))
        .id();
    let command_anchor = ProcessId::default();
    app.world_mut().spawn((command_anchor, ChildOf(stack)));
    app.world_mut()
        .resource_mut::<Messages<AgentRequestInput>>()
        .write(AgentRequestInput {
            request_id: AgentRequestId::new(),
            origin: CommandOrigin::Agent {
                sid: None,
                anchor: Some(ProcessId::default()),
            },
            request: AgentRequest::try_from(AgentPayload(&AgentFileTouched {
                anchor: command_anchor,
                path: std::env::temp_dir()
                    .join("vmux-mismatched-anchor.rs")
                    .to_string_lossy()
                    .into_owned(),
                line: None,
                col: None,
                end_col: None,
                kind: FileTouchKind::Read,
            }))
            .unwrap(),
        });

    app.update();

    let messages = app.world().resource::<Messages<TabDirectoryObserved>>();
    let mut cursor = messages.get_cursor();
    assert_eq!(cursor.read(messages).count(), 0);
}

#[derive(Component, Default)]
struct CapturedRunCwd(Option<PathBuf>);

fn capture_run_cwd(
    mut reader: MessageReader<AgentRequestReady>,
    mut tabs: Query<(&Tab, &mut CapturedRunCwd)>,
) {
    for request in reader.read() {
        if !matches!(
            AgentPayload::<Option<AgentRunProbe>>::try_from(&request.request),
            Ok(AgentPayload(Some(_)))
        ) {
            continue;
        }
        for (tab, mut captured) in &mut tabs {
            captured.0 =
                vmux_contract::space::WorkspaceCwd::resolve(tab.startup_dir.as_deref(), None).ok();
        }
    }
}

#[test]
fn edit_file_touch_rebinds_tab_in_same_frame() {
    let current = TestRepo::new("current");
    let observed = TestRepo::new("observed");
    let expected = observed
        .path()
        .canonicalize()
        .unwrap()
        .to_string_lossy()
        .into_owned();
    let mut settings = test_settings();
    settings.follow_files = false;
    let mut app = App::new();
    app.add_plugins((
        (
            bevy_app::TaskPoolPlugin::default(),
            bevy_time::TimePlugin,
            vmux_ecs::time::TimePlugin,
            vmux_ecs::OperationPlugin,
            vmux_job::JobsPlugin,
        ),
        LayoutContractPlugin,
    ))
    .add_systems(
        Update,
        apply_directory_observation.in_set(LayoutSet::TabDirectoryRebind),
    )
    .add_message::<FileViewModeRequest>()
    .add_message::<GlobalSearchRequest>()
    .add_message::<AgentRequestInput>()
    .add_message::<PageOpenRequest>()
    .add_plugins((
        vmux_contract::agent::AgentRequestDispatchPlugin,
        FollowPlugin,
    ))
    .add_systems(Update, capture_run_cwd.after(LayoutSet::TabDirectoryRebind));
    app.world_mut().spawn(settings);
    let tab = app
        .world_mut()
        .spawn((
            Tab {
                name: "test".into(),
                startup_dir: Some(current.path().to_string_lossy().into_owned()),
            },
            CapturedRunCwd::default(),
        ))
        .id();
    let pane = app.world_mut().spawn((Pane, ChildOf(tab))).id();
    let stack = app
        .world_mut()
        .spawn((StackBundle::default(), ChildOf(pane)))
        .id();
    let anchor = ProcessId::default();
    app.world_mut().spawn((anchor, ChildOf(stack)));
    app.world_mut()
        .resource_mut::<Messages<AgentRequestInput>>()
        .write(AgentRequestInput {
            request_id: AgentRequestId::new(),
            origin: CommandOrigin::Agent {
                sid: None,
                anchor: Some(anchor),
            },
            request: AgentRequest::try_from(AgentPayload(&AgentFileTouched {
                anchor,
                path: observed
                    .path()
                    .join("seed.txt")
                    .to_string_lossy()
                    .into_owned(),
                line: None,
                col: None,
                end_col: None,
                kind: FileTouchKind::Edit,
            }))
            .unwrap(),
        });
    app.world_mut()
        .resource_mut::<Messages<AgentRequestInput>>()
        .write(AgentRequestInput {
            request_id: AgentRequestId::new(),
            origin: CommandOrigin::Agent {
                sid: None,
                anchor: Some(anchor),
            },
            request: AgentRequest::try_from(AgentPayload(&AgentRunProbe { anchor })).unwrap(),
        });

    app.update();

    assert_eq!(
        app.world().get::<Tab>(tab).unwrap().startup_dir.as_deref(),
        Some(expected.as_str())
    );
    assert_eq!(
        app.world().get::<CapturedRunCwd>(tab).unwrap().0.as_deref(),
        Some(observed.path().canonicalize().unwrap().as_path())
    );
}

fn apply_directory_observation(
    mut observed: MessageReader<TabDirectoryObserved>,
    mut tabs: Query<&mut Tab>,
) {
    for event in observed.read() {
        let dir = if event.path.is_dir() {
            event.path.as_path()
        } else {
            event.path.parent().unwrap_or(event.path.as_path())
        };
        let canonical = dir.canonicalize().unwrap_or_else(|_| dir.to_path_buf());
        if let Ok(mut tab) = tabs.get_mut(event.tab) {
            tab.startup_dir = Some(canonical.to_string_lossy().into_owned());
        }
    }
}

#[test]
fn live_view_editor_policy_gates_file_follow_over_global_setting() {
    let mut app = file_touch_test_app();
    let (anchor, _) = spawn_file_touch_layout(&mut app, "file:///repo/old.rs", false);
    let session = app
        .world_mut()
        .spawn((
            Session,
            SessionId("s1".into()),
            vmux_ecs::ProcessAnchor(anchor),
            LiveViewPolicy::quiet(),
        ))
        .id();
    send_file_read(&mut app, anchor, "/repo/new.rs");
    app.update();
    assert_eq!(
        app.world_mut()
            .resource_mut::<Messages<PageOpenRequest>>()
            .drain()
            .count(),
        0
    );

    <crate::AgentSettings as vmux_feature::settings::SettingsSection>::get_mut_in(
        app.world_mut(),
    )
    .unwrap()
    .follow_files = false;
    app.world_mut().entity_mut(session).insert(LiveViewPolicy {
        editor: true,
        ..LiveViewPolicy::quiet()
    });
    send_file_read(&mut app, anchor, "/repo/live.rs");
    app.update();
    let opens: Vec<_> = app
        .world_mut()
        .resource_mut::<Messages<PageOpenRequest>>()
        .drain()
        .collect();
    assert_eq!(opens.len(), 1);
    assert_eq!(opens[0].url, "file:///repo/live.rs");
}

#[test]
fn live_view_terminal_policy_gates_process_presentation() {
    #[derive(Resource, Default)]
    struct Presented(Vec<(Entity, ProcessId)>);

    let mut app = file_touch_test_app();
    app.init_resource::<Presented>().add_observer(
        |trigger: On<ProcessPresentationRequest>, mut presented: ResMut<Presented>| {
            presented
                .0
                .push((trigger.event().owner, trigger.event().process_id));
        },
    );
    let quiet_session = app
        .world_mut()
        .spawn((Session, SessionId("quiet".into()), LiveViewPolicy::quiet()))
        .id();
    let live_session = app
        .world_mut()
        .spawn((
            Session,
            SessionId("live".into()),
            LiveViewPolicy {
                terminal: true,
                ..LiveViewPolicy::quiet()
            },
        ))
        .id();
    let quiet_pid = ProcessId::default();
    let live_pid = ProcessId::default();
    app.world_mut()
        .resource_mut::<Messages<AcpTerminalCreated>>()
        .write_batch([
            AcpTerminalCreated {
                sid: "quiet".into(),
                process_id: quiet_pid,
            },
            AcpTerminalCreated {
                sid: "live".into(),
                process_id: live_pid,
            },
        ]);
    app.update();
    let presented = &app.world().resource::<Presented>().0;
    assert_eq!(presented, &vec![(live_session, live_pid)]);
    assert_ne!(quiet_session, live_session);
}
