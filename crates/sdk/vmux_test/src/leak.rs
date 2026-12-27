use std::collections::HashSet;
use std::fmt::Write as _;

use bevy_app::App;
use bevy_ecs::prelude::{Entity, Name};

pub struct EntityLeakCheck {
    pub baseline: usize,
    pub baseline_ids: HashSet<Entity>,
}

impl From<&mut App> for EntityLeakCheck {
    fn from(app: &mut App) -> Self {
        app.update();
        app.update();
        let baseline_ids: HashSet<Entity> = app
            .world()
            .iter_entities()
            .map(|entity| entity.id())
            .collect();
        let baseline = baseline_ids.len();
        Self {
            baseline,
            baseline_ids,
        }
    }
}

pub struct EntityLeakAssertion;

impl<F: FnMut(&mut App)> From<(&mut App, usize, F)> for EntityLeakAssertion {
    fn from((app, cycles, mut cycle): (&mut App, usize, F)) -> Self {
        let check = EntityLeakCheck::from(&mut *app);
        for _ in 0..cycles {
            cycle(app);
        }
        Self::from((&check, &*app, cycles))
    }
}

impl From<(&EntityLeakCheck, &App, usize)> for EntityLeakAssertion {
    fn from((check, app, cycles): (&EntityLeakCheck, &App, usize)) -> Self {
        let after = app.world().iter_entities().count();
        if after == check.baseline {
            return Self;
        }
        let mut report = String::new();
        let _ = writeln!(
            report,
            "entity leak detected after {cycles} cycles: baseline={}, after={after}",
            check.baseline
        );
        let mut leaked: Vec<(Entity, String, Vec<String>)> = app
            .world()
            .iter_entities()
            .filter(|entity| !check.baseline_ids.contains(&entity.id()))
            .map(|entity| {
                let name = entity
                    .get::<Name>()
                    .map(|value| value.as_str().to_string())
                    .unwrap_or_else(|| "<unnamed>".to_string());
                let mut components: Vec<String> = entity
                    .archetype()
                    .components()
                    .iter()
                    .filter_map(|&component_id| {
                        app.world()
                            .components()
                            .get_info(component_id)
                            .map(|info| info.name().to_string())
                    })
                    .collect();
                components.sort();
                (entity.id(), name, components)
            })
            .collect();
        leaked.sort_by_key(|(entity, _, _)| *entity);
        for (entity, name, components) in leaked {
            let _ = writeln!(
                report,
                "  leaked entity {entity:?} name={name:?} components=[{}]",
                components.join(", ")
            );
        }
        panic!("{report}");
    }
}
