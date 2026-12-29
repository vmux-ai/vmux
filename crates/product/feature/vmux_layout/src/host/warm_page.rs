use std::collections::HashSet;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_contract::{PageNavigation, PageOpenHandled, PageOpenTask};
use vmux_ecs::page::{HostHistory, PageManifest, PageManifestMetadata, PrewarmMatch, PrewarmPage};
use vmux_ecs::{LayoutSet, PageOpenSet};

use crate::hosted_page::SurfaceBlocked;

use open::{PendingPageOpen, WarmPageOpener};
use pool::PoolPlugin;
pub use pool::{RendererPool, WarmPageSpare};

mod open;
mod pool;
#[cfg(test)]
mod tests;

pub struct PrewarmPagesPlugin;

impl Plugin for PrewarmPagesPlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            PrewarmPageOpenSet.in_set(LayoutSet::PrewarmPageOpen),
        )
        .add_plugins(PoolPlugin)
        .add_systems(
            Update,
            open.in_set(PageOpenSet::HandleKnownPages)
                .in_set(PrewarmPageOpenSet),
        );
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PrewarmPageOpenSet;

fn open(
    pages: Populated<&PrewarmPage>,
    manifests: Query<&PageManifest>,
    tasks: Populated<(Entity, &PageOpenTask), PendingPageOpen>,
    navigations: Query<&PageNavigation>,
    histories: Query<(), With<HostHistory>>,
    mut opener: WarmPageOpener,
) {
    let pages = pages.iter().collect::<Vec<_>>();
    let mut handled_stacks = HashSet::new();

    for (entity, task) in &tasks {
        if !navigations
            .get(task.stack)
            .is_ok_and(|navigation| navigation.0 == task.id)
        {
            continue;
        }
        let Some(page) = pages
            .iter()
            .copied()
            .find(|page| PrewarmMatch::from((*page, task.url.as_str())).0)
        else {
            continue;
        };
        if handled_stacks.insert((task.stack, page.url)) {
            let next = PageManifestMetadata::from((
                manifests.iter(),
                task.url.as_str(),
                page.title.as_str(),
            ))
            .0;
            let existing = {
                let hosted_browsers = opener.hosted_pages.p0();
                opener.children.get(task.stack).ok().and_then(|children| {
                    children
                        .iter()
                        .filter_map(|child| {
                            let (_, current, pending) = hosted_browsers.get(child).ok()?;
                            PrewarmMatch::from((page, current.url.as_str()))
                                .0
                                .then_some((child, pending))
                        })
                        .max_by_key(|(_, pending)| *pending)
                })
            };
            if !histories.contains(task.stack) {
                opener
                    .commands
                    .entity(task.stack)
                    .insert(HostHistory::default());
            }
            let except = existing.map(|(surface, _)| surface);
            let previous = opener
                .children
                .get(task.stack)
                .map(|children| {
                    children
                        .iter()
                        .filter(|child| Some(*child) != except)
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            for surface in &previous {
                opener.commands.entity(*surface).try_insert(SurfaceBlocked);
            }
            if let Some((existing, pending)) = existing {
                opener.reuse(task, existing, pending, next, previous);
                opener.commands.entity(entity).insert(PageOpenHandled);
                continue;
            }
            opener.attach_or_spawn(entity, task, page, next, previous);
            opener.commands.entity(entity).insert(PageOpenHandled);
        }
    }
}
