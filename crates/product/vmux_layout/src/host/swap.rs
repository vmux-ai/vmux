use bevy_ecs::prelude::*;

pub(in crate::host) struct SwapSiblings {
    pub(in crate::host) parent: Entity,
    pub(in crate::host) kind_positions: Vec<usize>,
    pub(in crate::host) a: usize,
    pub(in crate::host) b: usize,
}

impl Command for SwapSiblings {
    type Out = ();

    fn apply(self, world: &mut World) {
        if self.a == self.b {
            return;
        }
        let Some(children) = world.get::<Children>(self.parent) else {
            return;
        };
        let Some(&position_a) = self.kind_positions.get(self.a) else {
            return;
        };
        let Some(&position_b) = self.kind_positions.get(self.b) else {
            return;
        };
        let mut reordered = children.iter().collect::<Vec<_>>();
        reordered.swap(position_a, position_b);
        for &child in &reordered {
            if let Ok(mut entity) = world.get_entity_mut(child) {
                entity.remove::<ChildOf>();
            }
        }
        for child in reordered {
            if let Ok(mut entity) = world.get_entity_mut(child) {
                entity.insert(ChildOf(self.parent));
            }
        }
    }
}

pub(in crate::host) struct MoveSibling {
    pub(in crate::host) parent: Entity,
    pub(in crate::host) kind_positions: Vec<usize>,
    pub(in crate::host) from: usize,
    pub(in crate::host) to: usize,
}

impl Command for MoveSibling {
    type Out = ();

    fn apply(self, world: &mut World) {
        if self.from == self.to {
            return;
        }
        let Some(children) = world.get::<Children>(self.parent) else {
            return;
        };
        let mut kinds = self
            .kind_positions
            .iter()
            .map(|position| children[*position])
            .collect::<Vec<_>>();
        if self.from >= kinds.len() || self.to >= kinds.len() {
            return;
        }
        let moved = kinds.remove(self.from);
        kinds.insert(self.to, moved);
        let mut reordered = children.iter().collect::<Vec<_>>();
        for (position, entity) in self.kind_positions.iter().zip(kinds) {
            reordered[*position] = entity;
        }
        for &child in &reordered {
            if let Ok(mut entity) = world.get_entity_mut(child) {
                entity.remove::<ChildOf>();
            }
        }
        for child in reordered {
            if let Ok(mut entity) = world.get_entity_mut(child) {
                entity.insert(ChildOf(self.parent));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy_app::prelude::*;

    #[test]
    fn move_sibling_supports_arbitrary_reordering_without_moving_other_kinds() {
        let mut app = App::new();
        let parent = app.world_mut().spawn_empty().id();
        let first = app.world_mut().spawn(ChildOf(parent)).id();
        let separator = app.world_mut().spawn(ChildOf(parent)).id();
        let second = app.world_mut().spawn(ChildOf(parent)).id();
        let third = app.world_mut().spawn(ChildOf(parent)).id();

        MoveSibling {
            parent,
            kind_positions: vec![0, 2, 3],
            from: 0,
            to: 2,
        }
        .apply(app.world_mut());

        assert_eq!(
            app.world()
                .get::<Children>(parent)
                .unwrap()
                .iter()
                .collect::<Vec<_>>(),
            [second, separator, third, first]
        );
    }
}
