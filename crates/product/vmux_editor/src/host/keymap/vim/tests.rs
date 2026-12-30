use bevy_ecs::prelude::{Entity, World};

use super::*;
use crate::edit::document::Mode;
use crate::keymap::Mods;

impl Fixture {
    fn chord(key: &str, mods: Mods) -> KeyInput {
        KeyInput {
            key: key.into(),
            mods,
            repeat: false,
        }
    }

    fn ctrl() -> Mods {
        Mods {
            ctrl: true,
            ..Default::default()
        }
    }

    fn op(operator: Operator, target: Target) -> EditCommand {
        EditCommand::Op {
            operator,
            target,
            register: None,
        }
    }

    fn object(kind: TextObjectKind, around: bool, count: usize) -> Target {
        Target::TextObject(TextObject {
            kind,
            around,
            count,
        })
    }

    fn find(ch: char, forward: bool, till: bool) -> Motion {
        Motion::FindChar { ch, forward, till }
    }
}
mod basic;
mod visual_and_mappings;

pub(crate) struct Fixture {
    world: World,
    entity: Entity,
}

impl Fixture {
    pub(crate) fn with_mappings(specs: &[KeyMapping], leader: &str) -> Self {
        let mut world = World::new();
        let entity = world
            .spawn((
                VimKeymap::from((specs, leader)),
                Mode {
                    value: EditMode::Normal,
                },
            ))
            .id();
        Self { world, entity }
    }

    fn mapped(specs: &[(&str, &str, &str)]) -> Self {
        let mut mappings = Vec::with_capacity(specs.len());
        for (mode, lhs, rhs) in specs {
            mappings.push(KeyMapping {
                mode: (*mode).into(),
                lhs: (*lhs).into(),
                rhs: (*rhs).into(),
            });
        }
        Self::with_mappings(&mappings, " ")
    }

    fn run(&mut self, sequence: &[&str]) -> Vec<EditCommand> {
        let mut output = Vec::new();
        for key in sequence {
            output.extend(self.handle(&KeyInput {
                key: (*key).into(),
                mods: Mods::default(),
                repeat: false,
            }));
        }
        output
    }

    pub(crate) fn mode(&self) -> EditMode {
        self.world.get::<Mode>(self.entity).unwrap().value
    }

    pub(crate) fn handle(&mut self, key: &KeyInput) -> Vec<EditCommand> {
        let mode = self.mode();
        let (commands, next) = {
            let mut parser = self.world.get_mut::<VimKeymap>(self.entity).unwrap();
            let mut input = super::VimInput {
                parser: &mut parser,
                mode,
            };
            let mut commands = Vec::new();
            if input.parser.replaying {
                let _ = super::VimDispatched::from((&mut input, key, &mut commands));
            } else if !bool::from(&input.parser.mappings)
                || !super::MappedDispatch::from((&mut input, key, &mut commands)).0
            {
                let _ = super::RecordedDispatch::from((&mut input, key, &mut commands));
            }
            (commands, input.mode)
        };
        self.world.get_mut::<Mode>(self.entity).unwrap().value = next;
        commands
    }

    pub(crate) fn record_text(&mut self, text: &str) {
        let mut parser = self.world.get_mut::<VimKeymap>(self.entity).unwrap();
        if parser.replaying {
            return;
        }
        if let Some((_, body)) = parser.macro_record.as_mut() {
            body.push(Recorded::from(text.to_string()));
        }
        if parser.block_insert.is_some() {
            parser.block_text.push_str(text);
        }
        parser.pending_change.push(Recorded::from(text.to_string()));
        parser.in_change = true;
    }

    pub(crate) fn pointer_selection_mode(&mut self, extend: bool) -> Option<EditCommand> {
        let command = match (extend, self.mode()) {
            (true, EditMode::Normal) => Some(EditCommand::SetMode(EditMode::Visual)),
            (false, EditMode::Visual | EditMode::VisualLine | EditMode::VisualBlock) => {
                Some(EditCommand::SetMode(EditMode::Normal))
            }
            _ => None,
        };
        if let Some(EditCommand::SetMode(next)) = command.as_ref() {
            self.world.get_mut::<Mode>(self.entity).unwrap().value = *next;
        }
        command
    }
}

impl Default for Fixture {
    fn default() -> Self {
        Self::with_mappings(&[], " ")
    }
}
