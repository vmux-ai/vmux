use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;

pub struct PaginationPlugin;

impl Plugin for PaginationPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<PaginationGoToRequest>()
            .add_message::<PaginationStepRequest>()
            .add_message::<PaginationSetTotalRequest>()
            .configure_sets(Update, PaginationSet::Apply)
            .add_systems(
                Update,
                (set_total, go_to, step)
                    .chain()
                    .in_set(PaginationSet::Apply),
            );
    }
}

#[vmux_ecs::system_set]
pub enum PaginationSet {
    Apply,
}

#[derive(Component, Clone, Debug, PartialEq, Eq, Hash)]
pub struct PaginationEntry {
    pub id: String,
    pub current_page: usize,
    pub total_items: usize,
    pub page_size: usize,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct PaginationGoToRequest {
    pub id: String,
    pub page: usize,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct PaginationStepRequest {
    pub id: String,
    pub delta: isize,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct PaginationSetTotalRequest {
    pub id: String,
    pub total_items: usize,
    pub page_size: Option<usize>,
}

fn go_to(
    mut requests: MessageReader<PaginationGoToRequest>,
    mut entries: Query<&mut PaginationEntry>,
) {
    for request in requests.read() {
        for mut entry in &mut entries {
            if entry.id != request.id {
                continue;
            }
            let size = entry.page_size.max(1);
            let total_pages = entry.total_items.div_ceil(size).max(1);
            entry.current_page = request.page.clamp(1, total_pages);
        }
    }
}

fn step(
    mut requests: MessageReader<PaginationStepRequest>,
    mut entries: Query<&mut PaginationEntry>,
) {
    for request in requests.read() {
        for mut entry in &mut entries {
            if entry.id != request.id {
                continue;
            }
            let size = entry.page_size.max(1);
            let total_pages = entry.total_items.div_ceil(size).max(1);
            let next = if request.delta < 0 {
                entry
                    .current_page
                    .saturating_sub(request.delta.unsigned_abs())
            } else {
                entry.current_page.saturating_add(request.delta as usize)
            };
            entry.current_page = next.clamp(1, total_pages);
        }
    }
}

fn set_total(
    mut requests: MessageReader<PaginationSetTotalRequest>,
    mut entries: Query<&mut PaginationEntry>,
) {
    for request in requests.read() {
        for mut entry in &mut entries {
            if entry.id != request.id {
                continue;
            }
            entry.total_items = request.total_items;
            if let Some(size) = request.page_size {
                entry.page_size = size.max(1);
            }
            let size = entry.page_size.max(1);
            let total_pages = entry.total_items.div_ceil(size).max(1);
            entry.current_page = entry.current_page.clamp(1, total_pages);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pagination_clamps_steps_and_reclamps_when_total_shrinks() {
        let mut app = App::new();
        app.add_plugins(PaginationPlugin);

        let entity = app
            .world_mut()
            .spawn(PaginationEntry {
                id: "commits".into(),
                current_page: 1,
                total_items: 95,
                page_size: 10,
            })
            .id();

        app.world_mut().write_message(PaginationGoToRequest {
            id: "commits".into(),
            page: 99,
        });
        app.update();
        assert_eq!(
            app.world()
                .get::<PaginationEntry>(entity)
                .unwrap()
                .current_page,
            10
        );

        app.world_mut().write_message(PaginationSetTotalRequest {
            id: "commits".into(),
            total_items: 25,
            page_size: None,
        });
        app.update();
        assert_eq!(
            app.world()
                .get::<PaginationEntry>(entity)
                .unwrap()
                .current_page,
            3
        );
    }
}
