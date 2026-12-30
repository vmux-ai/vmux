use super::*;
use crate::CommandInvocation;
use crate::host::command_bar::CommandBarDismiss;
use crate::host::snapshot::CommandBarWorkspaceSnapshot;
use vmux_api::command_bar::{
    CommandBarCommandEntry, CommandBarPage, CommandBarPick, CommandBarPickRow, CommandBarPicker,
    CommandBarTab, CommandBarUiState, CommandPaletteActivateRequest, CommandPaletteAgent,
    CommandPaletteHighlightRequest, CommandPaletteHistoryMoveRequest, CommandPaletteSubmitRequest,
    ExRequest, InvokeRequest, OpenRequest, PathEntry, PickRequest, PromptRequest, SwitchTabRequest,
};
use vmux_api::open_target::OpenTarget;
use vmux_api::prompt_media::ChatAttachPaths;
use vmux_cef::prelude::{BinIpcEventRawChannel, Browsers};
use vmux_ecs::UiStateWrite;
use vmux_ecs::time::{Deadline, TimePlugin};

#[derive(Component, Default)]
struct CapturedPaletteOutputs {
    invocations: Vec<InvokeRequest>,
    opens: Vec<OpenRequest>,
    prompts: Vec<PromptRequest>,
    switches: Vec<SwitchTabRequest>,
    exes: Vec<ExRequest>,
    picks: Vec<PickRequest>,
    attachments: Vec<Vec<String>>,
    dismissals: u32,
}

impl CapturedPaletteOutputs {
    fn capture_invoke(
        trigger: On<vmux_ecs::UiEvent<InvokeRequest>>,
        mut captured: Query<&mut Self>,
    ) {
        if let Ok(mut captured) = captured.get_mut(trigger.event().page) {
            captured.invocations.push(trigger.event().payload.clone());
        }
    }

    fn capture_open(trigger: On<vmux_ecs::UiEvent<OpenRequest>>, mut captured: Query<&mut Self>) {
        if let Ok(mut captured) = captured.get_mut(trigger.event().page) {
            captured.opens.push(trigger.event().payload.clone());
        }
    }

    fn capture_prompt(
        trigger: On<vmux_ecs::UiEvent<PromptRequest>>,
        mut captured: Query<&mut Self>,
    ) {
        if let Ok(mut captured) = captured.get_mut(trigger.event().page) {
            captured.prompts.push(trigger.event().payload.clone());
        }
    }

    fn capture_switch(
        trigger: On<vmux_ecs::UiEvent<SwitchTabRequest>>,
        mut captured: Query<&mut Self>,
    ) {
        if let Ok(mut captured) = captured.get_mut(trigger.event().page) {
            captured.switches.push(trigger.event().payload.clone());
        }
    }

    fn capture_ex(trigger: On<vmux_ecs::UiEvent<ExRequest>>, mut captured: Query<&mut Self>) {
        if let Ok(mut captured) = captured.get_mut(trigger.event().page) {
            captured.exes.push(trigger.event().payload.clone());
        }
    }

    fn capture_pick(trigger: On<vmux_ecs::UiEvent<PickRequest>>, mut captured: Query<&mut Self>) {
        if let Ok(mut captured) = captured.get_mut(trigger.event().page) {
            captured.picks.push(trigger.event().payload.clone());
        }
    }

    fn capture_attach(
        trigger: On<vmux_ecs::UiEvent<ChatAttachPaths>>,
        mut captured: Query<&mut Self>,
    ) {
        if let Ok(mut captured) = captured.get_mut(trigger.event().page) {
            captured
                .attachments
                .push(trigger.event().payload.paths.clone());
        }
    }

    fn capture_dismiss(trigger: On<CommandBarDismiss>, mut captured: Query<&mut Self>) {
        if let Ok(mut captured) = captured.get_mut(trigger.event().webview) {
            captured.dismissals += 1;
        }
    }

    fn app() -> App {
        let mut app = App::new();
        app.add_plugins((
            bevy_app::TaskPoolPlugin::default(),
            TimePlugin,
            crate::CommandRuntimePlugin,
        ))
        .init_resource::<BinIpcEventRawChannel>()
        .add_plugins(PalettePlugin)
        .add_observer(Self::capture_invoke)
        .add_observer(Self::capture_open)
        .add_observer(Self::capture_prompt)
        .add_observer(Self::capture_switch)
        .add_observer(Self::capture_ex)
        .add_observer(Self::capture_pick)
        .add_observer(Self::capture_attach)
        .add_observer(Self::capture_dismiss);
        app
    }
}

#[test]
fn open_versions_reject_older_inputs() {
    let mut version = OpenVersion::default();

    assert_eq!(
        OpenVersionAcceptFn::from(&mut version)(OpenId(4)),
        Some(true)
    );
    assert_eq!(
        OpenVersionAcceptFn::from(&mut version)(OpenId(4)),
        Some(false)
    );
    assert_eq!(OpenVersionAcceptFn::from(&mut version)(OpenId(3)), None);
    assert_eq!(
        OpenVersionAcceptFn::from(&mut version)(OpenId(5)),
        Some(true)
    );
}

#[test]
fn request_generations_reject_previous_responses() {
    let mut generation = RequestGeneration::default();
    let first = u64::from(&mut generation);
    let second = u64::from(&mut generation);

    assert!(generation != first);
    assert!(generation == second);
}

#[test]
fn start_results_wait_for_the_latest_query_to_settle() {
    let open_id = OpenId(7);
    let now = Instant::now();
    let mut input = PaletteDraftInput {
        open_id,
        surface: CommandPaletteSurface::Start,
        ..Default::default()
    };

    let _ = DraftResultsSynced::from((&mut input, now));
    input.query = "co".to_string();
    let _ = DraftResultsSynced::from((&mut input, now));
    input.query = "codex".to_string();
    let _ = DraftResultsSynced::from((&mut input, now + Duration::from_millis(1)));

    assert_eq!(input.result_query, "");
    let _ = DraftResultsSettled::from((&mut input, now + Duration::from_millis(120)));
    assert_eq!(input.result_query, "");
    let _ = DraftResultsSettled::from((&mut input, now + Duration::from_millis(121)));
    assert_eq!(input.result_query, "codex");
}

#[test]
fn modal_results_follow_input_without_debounce() {
    let open_id = OpenId(7);
    let mut input = PaletteDraftInput {
        open_id,
        ..Default::default()
    };

    input.query = ">close".to_string();
    let _ = DraftResultsSynced::from((&mut input, Instant::now()));

    assert_eq!(input.result_query, ">close");
    assert!(input.result_pending.is_none());
}

#[test]
fn start_surface_initializes_with_the_none_open_id() {
    let mut app = CapturedPaletteOutputs::app();
    let page = app.world_mut().spawn(HostsLauncher).id();
    app.update();

    app.world_mut()
        .trigger(UiStateWrite::<CommandBarUiState>::from_event(
            page,
            &CommandBarOpenEvent {
                pages: vec![CommandBarPage {
                    url: "vmux://sessions/?agent=codex-acp".into(),
                    title: "Codex".into(),
                    prompt_target: true,
                    ..Default::default()
                }],
                ..Default::default()
            },
        ));
    app.update();

    let draft = app.world().get::<PaletteDraftInput>(page).unwrap();
    let snapshot = app.world().get::<PaletteSnapshot>(page).unwrap();
    assert!(draft.initialized);
    assert!(draft.surface.is_start());
    assert_eq!(snapshot.projection.composer.agents.len(), 1);
    assert_eq!(
        snapshot.projection.composer.agents[0].url,
        "vmux://sessions/?agent=codex-acp"
    );
}

#[test]
fn closed_panels_stop_building_palettes_and_reopening_restores_the_composer() {
    let mut app = CapturedPaletteOutputs::app();
    app.init_resource::<ProjectionBuilds>();
    let page = app.world_mut().spawn(RendersLauncherPanel).id();
    app.update();
    assert_eq!(app.world().resource::<ProjectionBuilds>().0, 0);
    let mut opened = CommandBarOpenEvent {
        open_id: OpenId(1),
        pages: vec![CommandBarPage {
            url: "vmux://sessions/?agent=codex".into(),
            title: "Codex".into(),
            prompt_target: true,
            ..Default::default()
        }],
        ..Default::default()
    };
    app.world_mut()
        .trigger(UiStateWrite::<CommandBarUiState>::from_event(page, &opened));
    app.update();
    let builds = app.world().resource::<ProjectionBuilds>().0;
    assert!(builds > 0);
    app.world_mut()
        .trigger(UiStateWrite::<CommandBarUiState>::from_event(
            page,
            &CommandBarOpenEvent::default(),
        ));
    app.update();
    app.update();
    assert_eq!(app.world().resource::<ProjectionBuilds>().0, builds);
    opened.open_id = OpenId(2);
    app.world_mut()
        .trigger(UiStateWrite::<CommandBarUiState>::from_event(page, &opened));
    app.update();
    assert_eq!(
        app.world()
            .get::<PaletteSnapshot>(page)
            .unwrap()
            .projection
            .composer
            .agents[0]
            .title,
        "Codex"
    );
}

#[test]
fn start_surface_refreshes_a_none_open_id_after_catalog_arrives() {
    let mut app = CapturedPaletteOutputs::app();
    let page = app.world_mut().spawn(HostsLauncher).id();
    app.update();

    app.world_mut()
        .trigger(UiStateWrite::<CommandBarUiState>::from_event(
            page,
            &CommandBarOpenEvent::default(),
        ));
    app.update();
    app.world_mut()
        .trigger(UiStateWrite::<CommandBarUiState>::from_event(
            page,
            &CommandBarOpenEvent {
                pages: vec![CommandBarPage {
                    url: "vmux://sessions/?agent=codex-acp".into(),
                    title: "Codex".into(),
                    prompt_target: true,
                    ..Default::default()
                }],
                ..Default::default()
            },
        ));
    app.update();

    let snapshot = app.world().get::<PaletteSnapshot>(page).unwrap();
    assert_eq!(snapshot.projection.composer.agents.len(), 1);
    assert!(!snapshot.projection.composer.loading);
}

#[test]
fn launcher_addition_attaches_palette_before_the_first_snapshot() {
    let mut app = CapturedPaletteOutputs::app();
    app.update();
    let page = app.world_mut().spawn_empty().id();
    app.world_mut().entity_mut(page).insert(HostsLauncher);
    app.world_mut()
        .trigger(UiStateWrite::<CommandBarUiState>::from_event(
            page,
            &CommandBarOpenEvent {
                commands: vec![CommandBarCommandEntry {
                    id: "settings".into(),
                    name: "Settings".into(),
                    shortcut: String::new(),
                }],
                ..Default::default()
            },
        ));
    app.update();

    let snapshot = app.world().get::<PaletteSnapshot>(page).unwrap();
    assert!(!snapshot.projection.composer.loading);
}

#[test]
fn page_entity_projects_palette_rows() {
    let open_id = OpenId(7);
    let mut app = CapturedPaletteOutputs::app();
    let page = app.world_mut().spawn(HostsLauncher).id();
    app.update();
    app.world_mut().entity_mut(page).insert((
        PaletteOpen(CommandBarOpenEvent {
            open_id,
            commands: vec![CommandBarCommandEntry {
                id: "close_tab".to_string(),
                name: "Close Tab".to_string(),
                shortcut: String::new(),
            }],
            ..Default::default()
        }),
        PaletteDraftInput {
            open_id,
            query: ">close".to_string(),
            ..Default::default()
        },
        PaletteSnapshot {
            open_id,
            ..Default::default()
        },
    ));

    app.update();

    let snapshot = app.world().get::<PaletteSnapshot>(page).unwrap();
    assert!(
        snapshot
            .projection
            .rows
            .iter()
            .any(|row| row.title == "Close Tab")
    );
}

#[test]
fn palette_key_commands_update_host_selection_and_menu_state() {
    let mut app = CapturedPaletteOutputs::app();
    let page = app.world_mut().spawn(HostsLauncher).id();
    app.update();

    let open_id = OpenId(7);
    app.world_mut().entity_mut(page).insert((
        PaletteOpen(CommandBarOpenEvent {
            open_id,
            commands: vec![
                CommandBarCommandEntry {
                    id: "close_tab".to_string(),
                    name: "Close Tab".to_string(),
                    shortcut: String::new(),
                },
                CommandBarCommandEntry {
                    id: "close_window".to_string(),
                    name: "Close Window".to_string(),
                    shortcut: String::new(),
                },
            ],
            ..Default::default()
        }),
        PaletteDraftInput {
            open_id,
            query: ">close".to_string(),
            ..Default::default()
        },
        PaletteSnapshot {
            open_id,
            ..Default::default()
        },
    ));
    app.update();
    app.world_mut()
        .resource_mut::<Messages<CommandInvocation>>()
        .write(CommandInvocation::new(page, "command_bar_next"));
    app.update();

    let input = app.world().get::<PaletteDraftInput>(page).unwrap();
    assert_eq!(input.selected, 1);
    assert!(input.navigating);
    assert_eq!(input.input_revision, 1);

    app.world_mut()
        .get_mut::<PaletteSnapshot>(page)
        .unwrap()
        .projection
        .composer
        .agents = vec![
        CommandPaletteAgent {
            url: "vmux://sessions/vibe/".to_string(),
            title: "Vibe".to_string(),
            icon: vmux_api::PageIcon::None,
            ..Default::default()
        },
        CommandPaletteAgent {
            url: "vmux://sessions/codex/".to_string(),
            title: "Codex".to_string(),
            icon: vmux_api::PageIcon::None,
            ..Default::default()
        },
    ];
    app.world_mut()
        .entity_mut(page)
        .insert((AgentMenuOpen, PaletteMenuCursor(0)));
    app.world_mut()
        .resource_mut::<Messages<CommandInvocation>>()
        .write(CommandInvocation::new(page, "command_bar_menu_next"));
    app.update();

    assert!(app.world().get::<AgentMenuOpen>(page).is_some());
    assert_eq!(app.world().get::<PaletteMenuCursor>(page).unwrap().0, 1);
}

#[test]
fn palette_history_is_recalled_in_host_state() {
    let open_id = OpenId(11);
    let mut app = CapturedPaletteOutputs::app();
    let page = app.world_mut().spawn(HostsLauncher).id();
    app.update();
    app.world_mut().entity_mut(page).insert((
        PaletteOpen(CommandBarOpenEvent {
            open_id,
            ..Default::default()
        }),
        PaletteDraftInput {
            open_id,
            query: "unfinished".to_string(),
            ..Default::default()
        },
        PaletteSnapshot {
            open_id,
            prompt_history: vec!["first".to_string(), "second".to_string()],
            ..Default::default()
        },
    ));

    app.world_mut().trigger(vmux_ecs::UiEvent {
        page,
        payload: CommandPaletteHistoryMoveRequest {
            open_id,
            older: true,
        },
    });

    let input = app.world().get::<PaletteDraftInput>(page).unwrap();
    assert_eq!(input.query, "second");
    assert_eq!(input.history_cursor, Some(1));
    assert_eq!(input.history_scratch, "unfinished");
    assert_eq!(input.input_revision, 1);

    app.world_mut().trigger(vmux_ecs::UiEvent {
        page,
        payload: CommandPaletteHistoryMoveRequest {
            open_id,
            older: false,
        },
    });

    let input = app.world().get::<PaletteDraftInput>(page).unwrap();
    assert_eq!(input.query, "unfinished");
    assert_eq!(input.history_cursor, None);
    assert_eq!(input.input_revision, 2);
}

#[test]
fn selecting_a_page_closes_its_inline_panel_before_any_ui_round_trip() {
    for keyboard in [false, true] {
        let mut app = CapturedPaletteOutputs::app();
        app.init_non_send::<Browsers>().add_plugins((
            super::super::controller::ControllerPlugin,
            super::super::panel::PanelPlugin,
        ));
        let stack = app.world_mut().spawn_empty().id();
        app.world_mut().spawn(CommandBarWorkspaceSnapshot {
            stack: Some(stack),
            ..Default::default()
        });
        let page = app
            .world_mut()
            .spawn((RendersLauncherPanel, CapturedPaletteOutputs::default()))
            .id();
        let other = app
            .world_mut()
            .spawn((
                RendersLauncherPanel,
                super::super::panel::CommandBarPanelActive,
            ))
            .id();
        app.update();
        let open_id = OpenId(11);
        let url = "vmux://tools/lsp";
        app.world_mut()
            .trigger(UiStateWrite::<CommandBarUiState>::from_event(
                page,
                &CommandBarOpenEvent {
                    open_id,
                    url: "vmux://tools/".into(),
                    target: Some(OpenTarget::InPlace),
                    pages: vec![CommandBarPage {
                        url: url.into(),
                        title: "LSP Servers".into(),
                        ..Default::default()
                    }],
                    ..Default::default()
                },
            ));
        app.update();
        assert!(
            app.world()
                .get::<super::super::panel::CommandBarPanelActive>(page)
                .is_some()
        );
        let index = app
            .world()
            .get::<PaletteSnapshot>(page)
            .unwrap()
            .projection
            .rows
            .iter()
            .position(|row| row.url == url)
            .expect("the provider page must be selectable");
        if keyboard {
            app.world_mut().trigger(vmux_ecs::UiEvent {
                page,
                payload: CommandPaletteHighlightRequest {
                    open_id,
                    index: index as u32,
                },
            });
            app.update();
            app.world_mut().trigger(vmux_ecs::UiEvent {
                page,
                payload: CommandPaletteSubmitRequest { open_id },
            });
        } else {
            app.world_mut().trigger(vmux_ecs::UiEvent {
                page,
                payload: CommandPaletteActivateRequest {
                    open_id,
                    index: index as u32,
                },
            });
        }
        app.world_mut().flush();
        assert!(
            app.world()
                .get::<super::super::panel::CommandBarPanelActive>(page)
                .is_none()
        );
        assert!(
            app.world()
                .get::<super::super::panel::CommandBarPanelActive>(other)
                .is_some()
        );
        assert!(
            !app.world()
                .get::<PaletteOpen>(page)
                .unwrap()
                .0
                .open_id
                .is_open()
        );
        assert_eq!(
            app.world()
                .get::<CapturedPaletteOutputs>(page)
                .unwrap()
                .opens,
            [OpenRequest {
                value: url.into(),
                open: Some(OpenTarget::InPlace),
            }]
        );
    }
}

#[test]
fn submission_dispatches_the_projected_row_in_host_ecs() {
    let mut app = CapturedPaletteOutputs::app();
    let page = app
        .world_mut()
        .spawn((HostsLauncher, CapturedPaletteOutputs::default()))
        .id();
    app.update();

    let open_id = OpenId(11);
    app.world_mut().entity_mut(page).insert((
        PaletteOpen(CommandBarOpenEvent {
            open_id,
            commands: vec![CommandBarCommandEntry {
                id: "close_tab".to_string(),
                name: "Close Tab".to_string(),
                shortcut: String::new(),
            }],
            ..Default::default()
        }),
        PaletteDraftInput {
            open_id,
            query: ">close".to_string(),
            navigating: true,
            ..Default::default()
        },
        PaletteSnapshot {
            open_id,
            ..Default::default()
        },
    ));
    app.update();
    app.world_mut().trigger(vmux_ecs::UiEvent {
        page,
        payload: CommandPaletteSubmitRequest { open_id },
    });
    app.update();

    let captured = app.world().get::<CapturedPaletteOutputs>(page).unwrap();
    assert_eq!(
        captured.invocations,
        [InvokeRequest {
            id: "close_tab".to_string(),
            open: None,
        }]
    );
    assert_eq!(
        app.world()
            .get::<PaletteDraftInput>(page)
            .unwrap()
            .close_revision,
        1
    );
    assert_eq!(captured.dismissals, 1);
}

#[test]
fn submission_dispatches_prompt_ex_pick_switch_and_file_attachment() {
    let mut app = CapturedPaletteOutputs::app();
    let page = app
        .world_mut()
        .spawn((HostsLauncher, CapturedPaletteOutputs::default()))
        .id();
    app.update();

    let open_id = OpenId(21);
    app.world_mut().entity_mut(page).insert((
        PaletteOpen(CommandBarOpenEvent {
            open_id,
            pages: vec![CommandBarPage {
                url: "vmux://sessions/?agent=vibe".into(),
                title: "Vibe".into(),
                prompt_target: true,
                ..Default::default()
            }],
            tabs: vec![CommandBarTab {
                title: "Docs".into(),
                url: "vmux://sessions/session-codex".into(),
                pane_id: 8,
                tab_index: 1,
                is_active: false,
                location: "space-1".into(),
            }],
            ..Default::default()
        }),
        PaletteDraftInput {
            open_id,
            surface: CommandPaletteSurface::Start,
            query: "fix the failing test".into(),
            result_query: "fix the failing test".into(),
            ..Default::default()
        },
        PaletteSnapshot {
            open_id,
            ..Default::default()
        },
    ));
    app.update();
    app.world_mut().trigger(vmux_ecs::UiEvent {
        page,
        payload: CommandPaletteSubmitRequest { open_id },
    });
    app.update();
    assert_eq!(
        app.world()
            .get::<CapturedPaletteOutputs>(page)
            .unwrap()
            .prompts,
        [PromptRequest {
            text: "fix the failing test".into(),
            target_url: Some("vmux://sessions/?agent=vibe".into()),
            attachments: Vec::new(),
        }]
    );

    let ex_id = OpenId(22);
    app.world_mut().entity_mut(page).insert((
        PaletteOpen(CommandBarOpenEvent {
            open_id: ex_id,
            ..Default::default()
        }),
        PaletteDraftInput {
            open_id: ex_id,
            surface: CommandPaletteSurface::Modal,
            query: ":noh".into(),
            result_query: ":noh".into(),
            ..Default::default()
        },
        PaletteSnapshot {
            open_id: ex_id,
            ..Default::default()
        },
    ));
    app.update();
    app.world_mut().trigger(vmux_ecs::UiEvent {
        page,
        payload: CommandPaletteSubmitRequest { open_id: ex_id },
    });
    app.update();
    assert_eq!(
        app.world()
            .get::<CapturedPaletteOutputs>(page)
            .unwrap()
            .exes,
        [ExRequest { line: "noh".into() }]
    );

    let pick_id = OpenId(23);
    let picker = CommandBarPicker::new("test.encoding-reopen");
    app.world_mut().entity_mut(page).insert((
        PaletteOpen(CommandBarOpenEvent {
            open_id: pick_id,
            picker: Some(picker.clone()),
            picks: vec![CommandBarPickRow {
                label: "Shift_JIS".into(),
                pick: CommandBarPick::Typed {
                    picker: picker.clone(),
                    value: "Shift_JIS".into(),
                },
            }],
            ..Default::default()
        }),
        PaletteDraftInput {
            open_id: pick_id,
            surface: CommandPaletteSurface::Modal,
            query: "shift".into(),
            result_query: "shift".into(),
            ..Default::default()
        },
        PaletteSnapshot {
            open_id: pick_id,
            ..Default::default()
        },
    ));
    app.update();
    app.world_mut().trigger(vmux_ecs::UiEvent {
        page,
        payload: CommandPaletteSubmitRequest { open_id: pick_id },
    });
    app.update();
    assert_eq!(
        app.world()
            .get::<CapturedPaletteOutputs>(page)
            .unwrap()
            .picks,
        [PickRequest {
            pick: CommandBarPick::Typed {
                picker,
                value: "Shift_JIS".into(),
            },
        }]
    );

    let attach_id = OpenId(24);
    app.world_mut().entity_mut(page).insert((
        PaletteOpen(CommandBarOpenEvent {
            open_id: attach_id,
            ..Default::default()
        }),
        PaletteDraftInput {
            open_id: attach_id,
            surface: CommandPaletteSurface::Start,
            query: "@main.rs".into(),
            result_query: "@main.rs".into(),
            ..Default::default()
        },
        PaletteSnapshot {
            open_id: attach_id,
            completions: vec![PathEntry {
                name: "src/main.rs".into(),
                is_dir: false,
                full_path: "/repo/src/main.rs".into(),
                project: "repo".into(),
            }],
            completions_total: 1,
            ..Default::default()
        },
    ));
    app.update();
    let before_close = app
        .world()
        .get::<PaletteDraftInput>(page)
        .unwrap()
        .close_revision;
    app.world_mut().trigger(vmux_ecs::UiEvent {
        page,
        payload: CommandPaletteSubmitRequest { open_id: attach_id },
    });
    app.update();
    let input = app.world().get::<PaletteDraftInput>(page).unwrap();
    assert_eq!(input.query, "");
    assert_eq!(input.close_revision, before_close);
    assert_eq!(
        app.world()
            .get::<CapturedPaletteOutputs>(page)
            .unwrap()
            .attachments,
        [vec!["/repo/src/main.rs".to_string()]]
    );
}

#[test]
fn palette_history_clamps_stale_cursor_and_resets_on_context_change() {
    let open_id = OpenId(31);
    let mut app = CapturedPaletteOutputs::app();
    let page = app.world_mut().spawn(HostsLauncher).id();
    app.update();
    app.world_mut().entity_mut(page).insert((
        PaletteOpen(CommandBarOpenEvent {
            open_id,
            ..Default::default()
        }),
        PaletteDraftInput {
            open_id,
            query: "stale".to_string(),
            history_cursor: Some(4),
            history_scratch: "draft".to_string(),
            ..Default::default()
        },
        PaletteSnapshot {
            open_id,
            prompt_history: vec!["only".to_string()],
            ..Default::default()
        },
    ));

    app.world_mut().trigger(vmux_ecs::UiEvent {
        page,
        payload: CommandPaletteHistoryMoveRequest {
            open_id,
            older: true,
        },
    });
    let input = app.world().get::<PaletteDraftInput>(page).unwrap();
    assert_eq!(input.query, "only");
    assert_eq!(input.history_cursor, Some(0));

    app.world_mut().trigger(vmux_ecs::UiEvent {
        page,
        payload: CommandPaletteHistoryMoveRequest {
            open_id,
            older: false,
        },
    });
    let input = app.world().get::<PaletteDraftInput>(page).unwrap();
    assert_eq!(input.query, "draft");
    assert_eq!(input.history_cursor, None);

    let mut prompt_app = App::new();
    prompt_app.add_plugins((
        bevy_app::TaskPoolPlugin::default(),
        prompt::PalettePromptPlugin,
    ));
    let prompt_page = prompt_app
        .world_mut()
        .spawn((
            PaletteContext {
                open_id,
                agent: "codex".to_string(),
                cwd: "/repo-a".to_string(),
                project: "/repo-a".to_string(),
            },
            PaletteDraftInput {
                open_id,
                query: "second".to_string(),
                ..Default::default()
            },
            PaletteSnapshot {
                open_id,
                ..Default::default()
            },
            prompt::PalettePrompt::default(),
        ))
        .id();
    prompt_app.update();

    {
        let mut entity = prompt_app.world_mut().entity_mut(prompt_page);
        let mut draft = entity.get_mut::<PaletteDraftInput>().unwrap();
        draft.history_cursor = Some(1);
        draft.history_scratch = "draft".to_string();
        entity.get_mut::<PaletteSnapshot>().unwrap().prompt_history =
            vec!["first".to_string(), "second".to_string()];
    }

    prompt_app
        .world_mut()
        .get_mut::<PaletteContext>(prompt_page)
        .unwrap()
        .agent = "claude".to_string();
    prompt_app.update();

    let input = prompt_app
        .world()
        .get::<PaletteDraftInput>(prompt_page)
        .unwrap();
    assert_eq!(input.history_cursor, None);
    assert!(input.history_scratch.is_empty());
    assert!(
        prompt_app
            .world()
            .get::<PaletteSnapshot>(prompt_page)
            .unwrap()
            .prompt_history
            .is_empty()
    );
}

#[test]
fn start_results_debounce_rearms_on_shift_and_settles_on_fake_clock() {
    let clock = Clock::fake(1_000);
    let mut app = CapturedPaletteOutputs::app();
    app.insert_resource(clock.clone());
    let page = app.world_mut().spawn(HostsLauncher).id();
    app.update();
    let open_id = OpenId(1);
    app.world_mut().entity_mut(page).insert((
        PaletteOpen(CommandBarOpenEvent {
            open_id,
            ..Default::default()
        }),
        PaletteDraftInput {
            open_id,
            surface: CommandPaletteSurface::Start,
            query: "al".to_string(),
            ..Default::default()
        },
        PaletteSnapshot {
            open_id,
            ..Default::default()
        },
    ));
    app.update();
    let first_due = app
        .world()
        .get::<Deadline<StartResultsDebounce>>(page)
        .expect("debounce deadline should be armed")
        .at;
    clock.advance(Duration::from_millis(60));
    app.world_mut()
        .get_mut::<PaletteDraftInput>(page)
        .unwrap()
        .query = "alpha".to_string();
    app.update();
    let shifted_due = app
        .world()
        .get::<Deadline<StartResultsDebounce>>(page)
        .expect("debounce deadline should be re-armed")
        .at;
    assert!(shifted_due > first_due);
    clock.advance(Duration::from_millis(120));
    app.update();
    assert_eq!(
        app.world()
            .get::<PaletteDraftInput>(page)
            .unwrap()
            .result_query,
        "alpha"
    );
}
