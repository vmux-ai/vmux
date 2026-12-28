use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::relationship::Relationship;
use vmux_ecs::LastActivatedAt;
use vmux_ecs::{Active, PageMetadata, PageOpenRequest, PageOpenTarget};

use crate::LauncherDismissRequest;
use crate::pane::Pane;
use crate::presentation::{Retiring, Transition};
use crate::tab::{CloseTabRequest, Tab};

use super::super::{
    CloseRequest, CloseStackReason, CloseStackRequest, OpenPolicy, OpenRequest, Stack,
    open_startup_url_if_no_stacks,
};
use super::{CollectedSpawns, build_app_with_collector, build_hierarchy};

#[test]
fn empty_active_pane_opens_the_start_page_even_when_other_tabs_have_stacks() {
    let mut app = App::new();
    app.add_plugins((bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin))
        .add_message::<LauncherDismissRequest>()
        .add_message::<PageOpenRequest>()
        .add_systems(Update, open_startup_url_if_no_stacks);

    let active_space = app
        .world_mut()
        .spawn((
            crate::space::Space,
            crate::space::CurrentSpace,
            Active,
            vmux_contract::EffectiveStartupUrl("vmux://start/".to_string()),
        ))
        .id();
    let old_space = app.world_mut().spawn(crate::space::Space).id();

    let old_tab = app
        .world_mut()
        .spawn((Tab::default(), LastActivatedAt(1), ChildOf(old_space)))
        .id();
    let old_pane = app
        .world_mut()
        .spawn((Pane, LastActivatedAt(1), ChildOf(old_tab)))
        .id();
    app.world_mut()
        .spawn((Stack::default(), LastActivatedAt(1), ChildOf(old_pane)));

    let active_tab = app
        .world_mut()
        .spawn((Tab::default(), LastActivatedAt(2), ChildOf(active_space)))
        .id();
    let active_pane = app
        .world_mut()
        .spawn((Pane, LastActivatedAt(2), ChildOf(active_tab)))
        .id();

    app.update();

    let opened = app
        .world_mut()
        .resource_mut::<Messages<PageOpenRequest>>()
        .drain()
        .collect::<Vec<_>>();
    let [request] = opened.as_slice() else {
        panic!("an empty active pane opens exactly one page");
    };
    assert_eq!(request.url, "vmux://start/");
    let PageOpenTarget::Stack(new_stack) = request.target else {
        panic!("the page is opened into a stack");
    };
    assert_eq!(
        app.world().get::<ChildOf>(new_stack).map(Relationship::get),
        Some(active_pane)
    );
}

#[test]
fn focused_space_without_a_tab_does_not_fill_another_spaces_pane() {
    let mut app = App::new();
    app.add_plugins((bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin))
        .add_message::<LauncherDismissRequest>()
        .add_message::<PageOpenRequest>()
        .add_systems(Update, open_startup_url_if_no_stacks);

    app.world_mut().spawn((
        crate::space::Space,
        crate::space::CurrentSpace,
        Active,
        vmux_contract::EffectiveStartupUrl("vmux://start/".to_string()),
    ));
    let other_space = app.world_mut().spawn(crate::space::Space).id();
    let other_tab = app
        .world_mut()
        .spawn((Tab::default(), LastActivatedAt(1), ChildOf(other_space)))
        .id();
    let other_pane = app
        .world_mut()
        .spawn((Pane, LastActivatedAt(1), ChildOf(other_tab)))
        .id();
    let existing = app
        .world_mut()
        .spawn((Stack::default(), LastActivatedAt(1), ChildOf(other_pane)))
        .id();

    app.update();

    assert!(app.world().get_entity(existing).is_ok());
    assert_eq!(
        app.world_mut()
            .query_filtered::<Entity, With<Stack>>()
            .iter(app.world())
            .count(),
        1
    );
    assert!(
        app.world_mut()
            .resource_mut::<Messages<PageOpenRequest>>()
            .drain()
            .next()
            .is_none()
    );
}

#[test]
fn empty_active_pane_does_not_open_a_page_when_tab_has_stacks() {
    let mut app = App::new();
    app.add_plugins((bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin))
        .add_message::<LauncherDismissRequest>()
        .add_message::<PageOpenRequest>()
        .add_systems(Update, open_startup_url_if_no_stacks);

    let tab_e = app
        .world_mut()
        .spawn((Tab::default(), LastActivatedAt(1)))
        .id();
    let pane_with_stack = app
        .world_mut()
        .spawn((Pane, LastActivatedAt(1), ChildOf(tab_e)))
        .id();
    app.world_mut().spawn((
        Stack::default(),
        LastActivatedAt(1),
        ChildOf(pane_with_stack),
    ));
    app.world_mut()
        .spawn((Pane, LastActivatedAt(2), ChildOf(tab_e)));

    app.update();

    assert!(
        app.world_mut()
            .resource_mut::<Messages<PageOpenRequest>>()
            .drain()
            .next()
            .is_none(),
        "the tab already shows a page, so an empty sibling pane is not one to fill"
    );
}

#[test]
fn a_pane_that_already_holds_a_stack_is_not_filled_again() {
    let mut app = App::new();
    app.add_plugins((bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin))
        .add_message::<LauncherDismissRequest>()
        .add_message::<PageOpenRequest>()
        .add_systems(Update, open_startup_url_if_no_stacks);

    let tab_e = app
        .world_mut()
        .spawn((Tab::default(), LastActivatedAt(1)))
        .id();
    let pane = app
        .world_mut()
        .spawn((Pane, LastActivatedAt(1), ChildOf(tab_e)))
        .id();
    app.world_mut()
        .spawn((Stack::default(), LastActivatedAt(1), ChildOf(pane)));

    app.update();

    assert!(
        app.world_mut()
            .resource_mut::<Messages<PageOpenRequest>>()
            .drain()
            .next()
            .is_none()
    );
}

#[test]
fn closing_last_stack_keeps_it_visible_until_startup_presents() {
    let mut app = build_app_with_collector();
    app.world_mut().spawn((
        vmux_ecs::page::StartupPage,
        vmux_ecs::page::PageManifest {
            route: "vmux://start/",
            url: "vmux://start/",
            asset_host: "start",
            owns_subtree: true,
            title: "Start",
            title_message_id: None,
            replaces_command: None,
            keywords: &[],
            icon: None,
            command_bar: true,
            startup: true,
            reports_title: false,
            placement: vmux_ecs::page::PagePlacement::DEFAULT,
        },
    ));
    let (tab, pane, original_stack) = build_hierarchy(&mut app, "");

    app.world_mut()
        .resource_mut::<Messages<CloseRequest>>()
        .write(CloseRequest);

    app.update();

    assert!(app.world().get_entity(original_stack).is_ok());
    assert!(app.world().get_entity(tab).is_ok());

    let collected = app.world().resource::<CollectedSpawns>();
    let [request] = collected.0.as_slice() else {
        panic!("one replacement page is opened");
    };
    let PageOpenTarget::Stack(replacement) = request.target else {
        panic!("replacement opens in a stack");
    };
    assert_eq!(request.url, "vmux://start/");
    assert_ne!(replacement, original_stack);
    assert_eq!(
        app.world().get::<Transition>(replacement),
        Some(&Transition::from((original_stack, original_stack, None)))
    );
    assert!(app.world().get::<Retiring>(original_stack).is_some());
    let close_requests: Vec<_> = app
        .world_mut()
        .resource_mut::<Messages<CloseTabRequest>>()
        .drain()
        .collect();
    assert!(close_requests.is_empty());
    assert_eq!(
        app.world()
            .get::<ChildOf>(original_stack)
            .map(Relationship::get),
        Some(pane)
    );
}

#[test]
fn closing_a_background_spaces_last_stack_uses_its_own_startup_url() {
    let mut app = build_app_with_collector();
    let background_space = app
        .world_mut()
        .spawn((
            crate::space::Space,
            vmux_contract::EffectiveStartupUrl("vmux://projects/background".to_string()),
        ))
        .id();
    let background_tab = app
        .world_mut()
        .spawn((
            Tab::default(),
            LastActivatedAt::now(),
            ChildOf(background_space),
        ))
        .id();
    let background_pane = app
        .world_mut()
        .spawn((Pane, LastActivatedAt::now(), ChildOf(background_tab)))
        .id();
    let background_stack = app
        .world_mut()
        .spawn((
            Stack::default(),
            LastActivatedAt::now(),
            ChildOf(background_pane),
        ))
        .id();
    app.world_mut().spawn((
        crate::space::Space,
        crate::space::CurrentSpace,
        Active,
        vmux_contract::EffectiveStartupUrl("vmux://sessions/".to_string()),
    ));

    app.world_mut()
        .resource_mut::<Messages<CloseStackRequest>>()
        .write(CloseStackRequest {
            stack: background_stack,
            reason: CloseStackReason::ByUser,
        });
    app.update();

    let collected = app.world().resource::<CollectedSpawns>();
    let [request] = collected.0.as_slice() else {
        panic!("one replacement page opens");
    };
    assert_eq!(request.url, "vmux://projects/background");
}

#[test]
fn closing_only_start_page_keeps_the_existing_stack() {
    let mut app = build_app_with_collector();
    let (_tab, _pane, stack) = build_hierarchy(&mut app, "vmux://start/");
    app.world_mut().entity_mut(stack).insert(PageMetadata {
        title: "Start".to_string(),
        url: "vmux://start/".to_string(),
        ..Default::default()
    });
    app.world_mut()
        .resource_mut::<Messages<CloseRequest>>()
        .write(CloseRequest);

    app.update();

    assert!(app.world().get_entity(stack).is_ok());
    assert!(app.world().resource::<CollectedSpawns>().0.is_empty());
    assert!(
        app.world_mut()
            .resource_mut::<Messages<CloseTabRequest>>()
            .drain()
            .next()
            .is_none()
    );
}

#[test]
fn open_in_new_stack_with_explicit_url() {
    let mut app = build_app_with_collector();
    let (_tab, pane, previous) = build_hierarchy(&mut app, "");

    app.world_mut()
        .resource_mut::<Messages<OpenRequest>>()
        .write(OpenRequest {
            url: Some("https://example.com".into()),
            policy: OpenPolicy::ReplaceStartup,
        });

    app.update();

    let collected = app.world().resource::<CollectedSpawns>();
    assert_eq!(collected.0.len(), 1, "expected one spawn request");
    match &collected.0[0] {
        PageOpenRequest {
            target: PageOpenTarget::Stack(stack),
            url,
            ..
        } => {
            assert_eq!(url, "https://example.com");
            assert_eq!(
                app.world().get::<ChildOf>(*stack).map(Relationship::get),
                Some(pane),
            );
            assert_eq!(
                app.world().get::<Transition>(*stack),
                Some(&Transition::from(previous)),
            );
        }
        other => panic!("expected PageOpenRequest, got {other:?}"),
    }
}

#[test]
fn open_focuses_an_existing_page_in_the_active_tab() {
    let mut app = build_app_with_collector();
    let (_tab, pane, existing) = build_hierarchy(&mut app, "");
    app.world_mut().entity_mut(existing).insert((
        LastActivatedAt(1),
        PageMetadata {
            url: "vmux://services/".into(),
            ..Default::default()
        },
    ));
    let active = app
        .world_mut()
        .spawn((
            Stack::default(),
            LastActivatedAt(2),
            PageMetadata {
                url: "vmux://projects/".into(),
                ..Default::default()
            },
            ChildOf(pane),
        ))
        .id();

    app.world_mut()
        .resource_mut::<Messages<OpenRequest>>()
        .write(OpenRequest {
            url: Some("vmux://services/".into()),
            policy: OpenPolicy::FocusExact,
        });
    app.update();

    assert!(app.world().resource::<CollectedSpawns>().0.is_empty());
    assert_eq!(
        app.world_mut()
            .query_filtered::<Entity, With<Stack>>()
            .iter(app.world())
            .count(),
        2
    );
    assert!(
        app.world().get::<LastActivatedAt>(existing).unwrap().0
            > app.world().get::<LastActivatedAt>(active).unwrap().0
    );
    assert_eq!(
        app.world().get::<Transition>(existing),
        Some(&Transition::from(active))
    );
}

#[test]
fn open_does_not_reuse_a_retiring_stack() {
    let mut app = build_app_with_collector();
    let (_tab, pane, retiring) = build_hierarchy(&mut app, "");
    app.world_mut().entity_mut(retiring).insert((
        Retiring,
        LastActivatedAt(1),
        PageMetadata {
            url: "vmux://services/".into(),
            ..Default::default()
        },
    ));
    app.world_mut().spawn((
        Stack::default(),
        LastActivatedAt(2),
        PageMetadata {
            url: "vmux://projects/".into(),
            ..Default::default()
        },
        ChildOf(pane),
    ));

    app.world_mut()
        .resource_mut::<Messages<OpenRequest>>()
        .write(OpenRequest {
            url: Some("vmux://services/".into()),
            policy: OpenPolicy::FocusExact,
        });
    app.update();

    let collected = app.world().resource::<CollectedSpawns>();
    let [request] = collected.0.as_slice() else {
        panic!("one replacement page is opened");
    };
    let PageOpenTarget::Stack(opened) = request.target else {
        panic!("replacement opens in a stack");
    };
    assert_ne!(opened, retiring);
    assert_eq!(app.world().get::<LastActivatedAt>(retiring).unwrap().0, 1);
}

#[test]
fn group_entrypoint_focuses_existing_page_without_navigation() {
    let mut app = build_app_with_collector();
    app.world_mut().spawn(vmux_ecs::page::PageManifest {
        route: "git://",
        url: "git://",
        asset_host: "git",
        owns_subtree: true,
        title: "Git",
        title_message_id: None,
        replaces_command: None,
        keywords: &[],
        icon: Some(vmux_api::BuiltinIcon::GitBranch),
        command_bar: true,
        startup: false,
        reports_title: false,
        placement: vmux_ecs::page::PagePlacement {
            group: "git",
            reuse: vmux_ecs::page::PageReuse::Group,
            ..vmux_ecs::page::PagePlacement::DEFAULT
        },
    });
    let (_tab, pane, existing) = build_hierarchy(&mut app, "");
    app.world_mut().entity_mut(existing).insert((
        LastActivatedAt(1),
        PageMetadata {
            url: "git://repo-a?branch=feature".into(),
            ..Default::default()
        },
    ));
    let active = app
        .world_mut()
        .spawn((
            Stack::default(),
            LastActivatedAt(2),
            PageMetadata {
                url: "vmux://projects/".into(),
                ..Default::default()
            },
            ChildOf(pane),
        ))
        .id();

    app.world_mut()
        .resource_mut::<Messages<OpenRequest>>()
        .write(OpenRequest {
            url: Some("git://".into()),
            policy: OpenPolicy::FocusReusable,
        });
    app.update();

    assert!(app.world().resource::<CollectedSpawns>().0.is_empty());
    assert!(
        app.world().get::<LastActivatedAt>(existing).unwrap().0
            > app.world().get::<LastActivatedAt>(active).unwrap().0
    );
}

#[test]
fn exact_focus_does_not_reuse_another_page_in_the_same_group() {
    let mut app = build_app_with_collector();
    app.world_mut().spawn(vmux_ecs::page::PageManifest {
        route: "git://",
        url: "git://",
        asset_host: "git",
        owns_subtree: true,
        title: "Git",
        title_message_id: None,
        replaces_command: None,
        keywords: &[],
        icon: Some(vmux_api::BuiltinIcon::GitBranch),
        command_bar: true,
        startup: false,
        reports_title: false,
        placement: vmux_ecs::page::PagePlacement {
            group: "git",
            reuse: vmux_ecs::page::PageReuse::Group,
            ..vmux_ecs::page::PagePlacement::DEFAULT
        },
    });
    let (_tab, pane, existing) = build_hierarchy(&mut app, "");
    app.world_mut().entity_mut(existing).insert(PageMetadata {
        url: "git://repo-a".into(),
        ..Default::default()
    });

    app.world_mut()
        .resource_mut::<Messages<OpenRequest>>()
        .write(OpenRequest {
            url: Some("git://repo-b".into()),
            policy: OpenPolicy::FocusExact,
        });
    app.update();

    let collected = app.world().resource::<CollectedSpawns>();
    let [request] = collected.0.as_slice() else {
        panic!("one page is opened");
    };
    let PageOpenTarget::Stack(opened) = request.target else {
        panic!("page opens in a stack");
    };
    assert_ne!(opened, existing);
    assert_eq!(
        app.world().get::<ChildOf>(opened).map(Relationship::get),
        Some(pane)
    );
}

#[test]
fn exact_group_page_is_preferred_over_another_group_member() {
    let mut app = build_app_with_collector();
    app.world_mut().spawn(vmux_ecs::page::PageManifest {
        route: "git://",
        url: "git://",
        asset_host: "git",
        owns_subtree: true,
        title: "Git",
        title_message_id: None,
        replaces_command: None,
        keywords: &[],
        icon: Some(vmux_api::BuiltinIcon::GitBranch),
        command_bar: true,
        startup: false,
        reports_title: false,
        placement: vmux_ecs::page::PagePlacement {
            group: "git",
            reuse: vmux_ecs::page::PageReuse::Group,
            ..vmux_ecs::page::PagePlacement::DEFAULT
        },
    });
    let (_tab, pane, first) = build_hierarchy(&mut app, "");
    app.world_mut().entity_mut(first).insert((
        LastActivatedAt(1),
        PageMetadata {
            url: "git://repo-a".into(),
            ..Default::default()
        },
    ));
    let exact = app
        .world_mut()
        .spawn((
            Stack::default(),
            LastActivatedAt(2),
            PageMetadata {
                url: "git://repo-b".into(),
                ..Default::default()
            },
            ChildOf(pane),
        ))
        .id();

    app.world_mut()
        .resource_mut::<Messages<OpenRequest>>()
        .write(OpenRequest {
            url: Some("git://repo-b".into()),
            policy: OpenPolicy::FocusReusable,
        });
    app.update();

    assert!(app.world().resource::<CollectedSpawns>().0.is_empty());
    assert!(
        app.world().get::<LastActivatedAt>(exact).unwrap().0
            > app.world().get::<LastActivatedAt>(first).unwrap().0
    );
}

#[test]
fn open_reuses_the_active_startup_stack() {
    let mut app = build_app_with_collector();
    let (_tab, _pane, stack) = build_hierarchy(&mut app, "vmux://start/");
    app.world_mut().entity_mut(stack).insert(PageMetadata {
        url: "vmux://start/".into(),
        ..Default::default()
    });

    app.world_mut()
        .resource_mut::<Messages<OpenRequest>>()
        .write(OpenRequest {
            url: Some("git://".into()),
            policy: OpenPolicy::ReplaceStartup,
        });

    app.update();

    let collected = app.world().resource::<CollectedSpawns>();
    let [request] = collected.0.as_slice() else {
        panic!("one page is opened");
    };
    assert!(matches!(request.target, PageOpenTarget::Stack(target) if target == stack));
    assert_eq!(request.url, "git://");
    assert_eq!(
        app.world_mut()
            .query_filtered::<Entity, With<Stack>>()
            .iter(app.world())
            .count(),
        1
    );
}

#[test]
fn exact_open_does_not_reuse_a_retiring_stack() {
    let mut app = build_app_with_collector();
    let (_tab, pane, active) = build_hierarchy(&mut app, "vmux://start/");
    app.world_mut().entity_mut(active).insert(PageMetadata {
        url: "vmux://projects/".into(),
        ..Default::default()
    });
    let retiring = app
        .world_mut()
        .spawn((
            Stack::default(),
            Retiring,
            LastActivatedAt(2),
            PageMetadata {
                url: "vmux://sessions/".into(),
                ..Default::default()
            },
            ChildOf(pane),
        ))
        .id();

    app.world_mut()
        .resource_mut::<Messages<OpenRequest>>()
        .write(OpenRequest {
            url: Some("vmux://sessions/".into()),
            policy: OpenPolicy::FocusExact,
        });
    app.update();

    let collected = app.world().resource::<CollectedSpawns>();
    let [request] = collected.0.as_slice() else {
        panic!("one page is opened");
    };
    let PageOpenTarget::Stack(opened) = request.target else {
        panic!("page opens in a stack");
    };
    assert_ne!(opened, retiring);
    assert!(app.world().get::<Retiring>(opened).is_none());
}

#[test]
fn forced_new_stack_does_not_reuse_the_active_startup_stack() {
    let mut app = build_app_with_collector();
    let (_tab, pane, startup) = build_hierarchy(&mut app, "vmux://start/");
    app.world_mut().entity_mut(startup).insert(PageMetadata {
        url: "vmux://start/".into(),
        ..Default::default()
    });

    app.world_mut()
        .resource_mut::<Messages<OpenRequest>>()
        .write(OpenRequest {
            url: Some("git://".into()),
            policy: OpenPolicy::NewStack,
        });

    app.update();

    let collected = app.world().resource::<CollectedSpawns>();
    let [request] = collected.0.as_slice() else {
        panic!("one page is opened");
    };
    let PageOpenTarget::Stack(opened) = request.target else {
        panic!("page opens in a stack");
    };
    assert_ne!(opened, startup);
    assert_eq!(
        app.world().get::<ChildOf>(opened).map(Relationship::get),
        Some(pane)
    );
    assert_eq!(
        app.world().get::<Transition>(opened),
        Some(&Transition::from(startup))
    );
}

#[test]
fn exact_focus_does_not_replace_the_active_startup_stack() {
    let mut app = build_app_with_collector();
    let (_tab, _pane, startup) = build_hierarchy(&mut app, "vmux://start/");
    app.world_mut().entity_mut(startup).insert(PageMetadata {
        url: "vmux://start/".into(),
        ..Default::default()
    });

    app.world_mut()
        .resource_mut::<Messages<OpenRequest>>()
        .write(OpenRequest {
            url: Some("git://".into()),
            policy: OpenPolicy::FocusExact,
        });
    app.update();

    let collected = app.world().resource::<CollectedSpawns>();
    let [request] = collected.0.as_slice() else {
        panic!("one page is opened");
    };
    assert!(matches!(request.target, PageOpenTarget::Stack(opened) if opened != startup));
}

#[test]
fn open_reuses_the_active_startup_stack_once_per_batch() {
    let mut app = build_app_with_collector();
    let (_tab, _pane, stack) = build_hierarchy(&mut app, "vmux://start/");
    app.world_mut().entity_mut(stack).insert(PageMetadata {
        url: "vmux://start/".into(),
        ..Default::default()
    });
    app.world_mut()
        .resource_mut::<Messages<OpenRequest>>()
        .write(OpenRequest {
            url: Some("git://".into()),
            policy: OpenPolicy::ReplaceStartup,
        });
    app.world_mut()
        .resource_mut::<Messages<OpenRequest>>()
        .write(OpenRequest {
            url: Some("vmux://sessions/".into()),
            policy: OpenPolicy::ReplaceStartup,
        });

    app.update();

    let collected = app.world().resource::<CollectedSpawns>();
    let [first, second] = collected.0.as_slice() else {
        panic!("two pages are opened");
    };
    assert!(matches!(first.target, PageOpenTarget::Stack(target) if target == stack));
    assert!(matches!(second.target, PageOpenTarget::Stack(target) if target != stack));
}

#[test]
fn open_in_new_stack_none_url_opens_the_start_page() {
    let mut app = build_app_with_collector();
    let (_tab, pane, _stack) = build_hierarchy(&mut app, "vmux://start/");

    app.world_mut()
        .resource_mut::<Messages<OpenRequest>>()
        .write(OpenRequest {
            url: None,
            policy: OpenPolicy::ReplaceStartup,
        });

    app.update();

    let opened = app
        .world_mut()
        .resource_mut::<Messages<PageOpenRequest>>()
        .drain()
        .collect::<Vec<_>>();
    let [request] = opened.as_slice() else {
        panic!("a new stack opens exactly one page");
    };
    assert_eq!(request.url, "vmux://start/");
    let PageOpenTarget::Stack(opened_stack) = request.target else {
        panic!("a new stack is opened by entity");
    };
    assert_eq!(
        app.world()
            .get::<ChildOf>(opened_stack)
            .map(Relationship::get),
        Some(pane),
    );
}

#[test]
fn in_new_stack_with_no_url_uses_startup_url() {
    let mut app = build_app_with_collector();
    let (_tab, _pane, _stack) = build_hierarchy(&mut app, "https://startup.test");

    app.world_mut()
        .resource_mut::<Messages<OpenRequest>>()
        .write(OpenRequest {
            url: None,
            policy: OpenPolicy::ReplaceStartup,
        });

    app.update();

    let collected = app.world().resource::<CollectedSpawns>();
    assert_eq!(collected.0.len(), 1);
    assert_eq!(collected.0[0].url, "https://startup.test");
}
