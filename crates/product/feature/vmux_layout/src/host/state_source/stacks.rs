use std::path::PathBuf;

use bevy::ecs::relationship::Relationship;
use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use vmux_api::VmuxRoute;
use vmux_ecs::page::HostHistory;
use vmux_ecs::{PageIdentity, PageMetadata, UiStateWrite};
use vmux_git::RepoInfoCache;

use crate::NavigationState;
use crate::cef::Browser;
use crate::event::{AddressParts, StackNavigationState, StackRow};
use crate::hosted_page::StackSurface;
use crate::pane::Zoomed;
use crate::presentation::Retiring;
use crate::projection::{LayoutUiProjectionSet, StackProjection};
use crate::stack::{FocusedStack, Stack};
use crate::state::LayoutUiState;

use super::{LayoutProjection, PagePresentation};

pub(super) struct StacksPlugin;

impl Plugin for StacksPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(PostUpdate, push.in_set(LayoutUiProjectionSet::Source));
    }
}

#[derive(SystemParam)]
struct NavigationRows<'w, 's> {
    browsers: Query<
        'w,
        's,
        (
            Entity,
            &'static PageMetadata,
            &'static ChildOf,
            Option<&'static NavigationState>,
            Option<&'static HostHistory>,
            Option<&'static PageIdentity>,
        ),
        With<Browser>,
    >,
    stacks: Query<
        'w,
        's,
        (&'static PageMetadata, Option<&'static HostHistory>),
        (With<Stack>, Without<Retiring>),
    >,
    zoomed: Query<'w, 's, (), With<Zoomed>>,
    focus: FocusedStack<'w, 's>,
    surfaces: StackSurface<'w, 's>,
    retiring: Query<'w, 's, (), With<Retiring>>,
    parents: Query<'w, 's, &'static ChildOf>,
    repos: Option<Single<'w, 's, &'static mut RepoInfoCache>>,
}

impl NavigationRows<'_, '_> {
    fn row(
        &mut self,
        metadata: &PageMetadata,
        identity: Option<&PageIdentity>,
        active: bool,
    ) -> StackRow {
        let title = PagePresentation::title(metadata, identity);
        let address = match vmux_path::FileUrl::parse(&metadata.url).and_then(|url| url.path()) {
            None if VmuxRoute::parse(&metadata.url).is_some() => {
                AddressParts::internal(&metadata.url)
            }
            None => AddressParts::web(&metadata.url, &title),
            Some(path) => {
                let dir = path
                    .is_dir()
                    .then_some(path.as_path())
                    .or_else(|| path.parent());
                if let Some(info) = dir.and_then(|d| {
                    self.repos
                        .as_mut()?
                        .bypass_change_detection()
                        .store
                        .snapshot(d)
                }) {
                    AddressParts::in_repo(&path, &info.repo_root, &info.name, &info.branch)
                } else {
                    AddressParts::on_disk(
                        &path,
                        &vmux_path::UserHome::current()
                            .map(PathBuf::from)
                            .unwrap_or_default(),
                    )
                }
            }
        };
        StackRow {
            address,
            title,
            url: metadata.url.clone(),
            icon: metadata.icon.clone(),
            is_active: active,
            bg_color: metadata.bg_color.clone(),
        }
    }

    fn snapshot(&mut self) -> StackNavigationState {
        let (mut rows, mut can_go_back, mut can_go_forward, mut found) =
            (Vec::new(), false, false, false);
        if let Some(active_stack) = self.focus.live_stack() {
            let mut pending_rows = Vec::new();
            for (browser, metadata, parent, navigation, history, identity) in &self.browsers {
                let stack = parent.get();
                if self.retiring.contains(stack)
                    || !self.surfaces.is_current(stack, browser)
                    || self.parents.get(stack).ok().map(Relationship::get) != self.focus.pane
                {
                    continue;
                }
                let is_active = stack == active_stack;
                let stack_entry = is_active.then(|| self.stacks.get(stack).ok()).flatten();
                if is_active {
                    found = true;
                    let route_h = stack_entry.and_then(|(m, h)| VmuxRoute::parse(&m.url).and(h));
                    if let Some(history) = route_h.or(history) {
                        can_go_back = history.cursor > 0;
                        can_go_forward = history.cursor + 1 < history.entries.len();
                    } else if let Some(nav) = navigation {
                        (can_go_back, can_go_forward) = (nav.can_go_back, nav.can_go_forward);
                    }
                }
                let projected =
                    PagePresentation::metadata(stack_entry.map(|(m, _)| m), Some(metadata))
                        .unwrap_or(metadata);
                let identity = PagePresentation::identity(projected, Some(metadata), identity);
                pending_rows.push((projected.clone(), identity.cloned(), is_active));
            }
            for (projected, identity, is_active) in pending_rows {
                rows.push(self.row(&projected, identity.as_ref(), is_active));
            }
            if !found
                && let Ok((metadata, history)) = self.stacks.get(active_stack)
                && !metadata.url.is_empty()
            {
                if let Some(h) = VmuxRoute::parse(&metadata.url).and(history) {
                    (can_go_back, can_go_forward) = (h.cursor > 0, h.cursor + 1 < h.entries.len());
                }
                let metadata = metadata.clone();
                rows.push(self.row(&metadata, None, true));
            }
        }
        StackNavigationState {
            stacks: rows,
            can_go_back,
            can_go_forward,
            is_zoomed: self.focus.tab.is_some_and(|tab| self.zoomed.contains(tab)),
        }
    }
}

fn push(mut projection: LayoutProjection<StackNavigationState>, mut rows: NavigationRows) {
    let Some(target) = projection.target() else {
        return;
    };
    let payload = rows.snapshot();
    let body = ron::ser::to_string(&payload).unwrap_or_default();
    if !projection.should_emit(target, body) {
        return;
    }
    projection
        .commands
        .entity(target.entity)
        .insert(StackProjection(payload.clone()));
    projection
        .commands
        .trigger(UiStateWrite::<LayoutUiState>::from_event(
            target.entity,
            &payload,
        ));
}
