use std::ops::{Deref, DerefMut};

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_window::PrimaryWindow;
use bevy_window::prelude::*;
use vmux_contract::{ArchivedPage, PageArchiveRequest};
use vmux_ecs::LastActivatedAt;
use vmux_ecs::{PageMetadata, PageOpenRequest};
use vmux_manifest::settings::SettingsSection;

use super::super::ArchivePlugin;
use super::super::reopen::ReopenClosedPage;
use crate::pane::{Pane, PaneId};
use crate::presentation::PresentationPlugin;
use crate::settings::LayoutSettings;
use crate::space::{Space, SpaceId};
use crate::stack::{CloseStackReason, CloseStackRequest, Stack, StackPlugin};
use crate::tab::{CloseTabRequest, Tab};

pub(super) struct Fixture {
    pub(super) app: App,
}

impl Deref for Fixture {
    type Target = App;

    fn deref(&self) -> &App {
        &self.app
    }
}

impl DerefMut for Fixture {
    fn deref_mut(&mut self) -> &mut App {
        &mut self.app
    }
}

impl Fixture {
    pub(super) fn page(url: &str, closed_at: i64) -> ArchivedPage {
        ArchivedPage {
            url: url.to_string(),
            title: String::new(),
            space_id: "s".to_string(),
            closed_at,
            launch: None,
            tab_index: None,
        }
    }

    pub(super) fn drain_archive_reqs(&mut self) -> Vec<PageArchiveRequest> {
        self.app
            .world_mut()
            .resource_mut::<Messages<PageArchiveRequest>>()
            .drain()
            .collect()
    }

    pub(super) fn new() -> Self {
        let mut app = App::new();
        app.add_plugins(ArchivePlugin)
            .add_message::<CloseStackRequest>();
        <LayoutSettings as SettingsSection>::ensure_in(app.world_mut());
        app.world_mut().spawn((Window::default(), PrimaryWindow));
        Self { app }
    }

    pub(super) fn request_close(&mut self, stack: Entity) {
        self.app
            .world_mut()
            .resource_mut::<Messages<CloseStackRequest>>()
            .write(CloseStackRequest {
                stack,
                reason: CloseStackReason::ByUser,
            });
        self.app.update();
    }

    pub(super) fn closing() -> Self {
        let mut app = App::new();
        app.add_plugins((
            (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
            StackPlugin,
            PresentationPlugin,
            ArchivePlugin,
        ))
        .add_message::<CloseTabRequest>()
        .add_message::<PageOpenRequest>();
        <LayoutSettings as SettingsSection>::ensure_in(app.world_mut());
        app.world_mut().spawn((Window::default(), PrimaryWindow));
        Self { app }
    }

    pub(super) fn spawn_inactive_and_active_stacks(&mut self) -> (Entity, Entity) {
        let space = self
            .app
            .world_mut()
            .spawn((Space, SpaceId("s1".to_string())))
            .id();
        let tab = self
            .app
            .world_mut()
            .spawn((Tab::default(), LastActivatedAt(1), ChildOf(space)))
            .id();
        let pane = self
            .app
            .world_mut()
            .spawn((
                Pane,
                PaneId("leaf".to_string()),
                LastActivatedAt(1),
                ChildOf(tab),
            ))
            .id();
        let inactive = self
            .app
            .world_mut()
            .spawn((
                Stack::default(),
                PageMetadata {
                    url: "https://inactive.example".to_string(),
                    ..Default::default()
                },
                LastActivatedAt(1),
                ChildOf(pane),
            ))
            .id();
        let active = self
            .app
            .world_mut()
            .spawn((
                Stack::default(),
                PageMetadata {
                    url: "https://active.example".to_string(),
                    ..Default::default()
                },
                LastActivatedAt(2),
                ChildOf(pane),
            ))
            .id();
        (inactive, active)
    }

    pub(super) fn archived_urls(&mut self) -> Vec<String> {
        self.app
            .world_mut()
            .query::<&ArchivedPage>()
            .iter(self.app.world())
            .map(|page| page.url.clone())
            .collect()
    }

    pub(super) fn dispatch_reopen(&mut self) {
        self.app
            .world_mut()
            .resource_mut::<Messages<ReopenClosedPage>>()
            .write(ReopenClosedPage);
        self.app.update();
    }

    pub(super) fn drain_opens(&mut self) -> Vec<PageOpenRequest> {
        self.app
            .world_mut()
            .resource_mut::<Messages<PageOpenRequest>>()
            .drain()
            .collect()
    }
}
