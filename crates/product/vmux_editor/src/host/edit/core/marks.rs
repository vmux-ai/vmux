use super::*;
use crate::edit::motion::FirstNonBlank;
use crate::host::editing::document::{ChangeListNavigated, JumpListNavigated, MarkJumped, MarkSet};

pub(super) const MAX_CHANGE_LIST: usize = 256;
pub(super) const MAX_JUMP_LIST: usize = 256;

pub(super) struct ChangeRecorded;

impl From<(&mut Navigation, usize)> for ChangeRecorded {
    fn from((navigation, at): (&mut Navigation, usize)) -> Self {
        if navigation.changes.last() != Some(&at) {
            navigation.changes.push(at);
            if navigation.changes.len() > MAX_CHANGE_LIST {
                let excess = navigation.changes.len() - MAX_CHANGE_LIST;
                navigation.changes.drain(..excess);
                navigation.change_index = navigation.change_index.saturating_sub(excess);
            }
        }
        navigation.change_index = navigation.changes.len().saturating_sub(1);
        Self
    }
}

struct JumpRecorded;

impl From<(&mut Navigation, usize)> for JumpRecorded {
    fn from((navigation, at): (&mut Navigation, usize)) -> Self {
        let index = navigation.jump_index.min(navigation.jumps.len());
        navigation.jumps.truncate(index);
        if navigation.jumps.last() == Some(&at) {
            navigation.jump_index = navigation.jumps.len();
            return Self;
        }
        navigation.jumps.push(at);
        if navigation.jumps.len() > MAX_JUMP_LIST {
            let excess = navigation.jumps.len() - MAX_JUMP_LIST;
            navigation.jumps.drain(..excess);
        }
        navigation.jump_index = navigation.jumps.len();
        Self
    }
}

#[derive(Clone, Copy)]
struct JumpStepped(Option<usize>);

impl From<(&mut Navigation, usize, bool, usize)> for JumpStepped {
    fn from((navigation, here, back, count): (&mut Navigation, usize, bool, usize)) -> Self {
        for _ in 0..count.max(1) {
            if back {
                if navigation.jump_index == 0 {
                    break;
                }
                if navigation.jump_index == navigation.jumps.len() {
                    navigation.jumps.push(here);
                    if navigation.jumps.len() > MAX_JUMP_LIST {
                        let excess = navigation.jumps.len() - MAX_JUMP_LIST;
                        navigation.jumps.drain(..excess);
                        navigation.jump_index = navigation.jump_index.saturating_sub(excess);
                    }
                    if navigation.jump_index == 0 {
                        break;
                    }
                }
                navigation.jump_index -= 1;
            } else {
                if navigation.jump_index + 1 >= navigation.jumps.len() {
                    break;
                }
                navigation.jump_index += 1;
            }
        }
        Self(navigation.jumps.get(navigation.jump_index).copied())
    }
}

pub(super) struct JumpPushed;

impl From<&mut EditCoreItem<'_, '_>> for JumpPushed {
    fn from(core: &mut EditCoreItem<'_, '_>) -> Self {
        let at = PrimarySelection::from(&*core.carets).0.head;
        let _ = JumpRecorded::from((&mut *core.navigation, at));
        Self
    }
}

impl From<(&mut EditCoreItem<'_, '_>, char)> for MarkSet {
    fn from((core, name): (&mut EditCoreItem<'_, '_>, char)) -> Self {
        let head = PrimarySelection::from(&*core.carets).0.head;
        core.navigation.marks.insert(name, head);
        Self(false)
    }
}

impl From<(&mut EditCoreItem<'_, '_>, char, bool)> for MarkJumped {
    fn from((core, name, linewise): (&mut EditCoreItem<'_, '_>, char, bool)) -> Self {
        if let Some(&at) = core.navigation.marks.get(&name) {
            let at = at.min(CharLen::from(&core.buffer.rope).0);
            let _ = JumpPushed::from(&mut *core);
            let target = if linewise {
                FirstNonBlank::from((&*core.buffer, at)).0
            } else {
                at
            };
            if matches!(
                core.mode.value,
                EditMode::Visual | EditMode::VisualLine | EditMode::VisualBlock
            ) {
                let _ = CaretHeadSet::from((core, target));
            } else {
                let _ = CaretSet::from((core, target));
            }
        }
        Self(false)
    }
}

impl From<(&mut EditCoreItem<'_, '_>, bool, usize)> for JumpListNavigated {
    fn from((core, back, count): (&mut EditCoreItem<'_, '_>, bool, usize)) -> Self {
        let here = PrimarySelection::from(&*core.carets).0.head;
        if let Some(at) = JumpStepped::from((&mut *core.navigation, here, back, count)).0 {
            let target = at.min(CharLen::from(&core.buffer.rope).0);
            let _ = CaretSet::from((core, target));
        }
        Self(false)
    }
}

impl From<(&mut EditCoreItem<'_, '_>, bool, usize)> for ChangeListNavigated {
    fn from((core, back, count): (&mut EditCoreItem<'_, '_>, bool, usize)) -> Self {
        if !core.navigation.changes.is_empty() {
            let last = core.navigation.changes.len() - 1;
            core.navigation.change_index = if back {
                core.navigation.change_index.saturating_sub(count.max(1))
            } else {
                (core.navigation.change_index + count.max(1)).min(last)
            };
            let at = core.navigation.changes[core.navigation.change_index.min(last)];
            let target = at.min(CharLen::from(&core.buffer.rope).0);
            let _ = CaretSet::from((core, target));
        }
        Self(false)
    }
}

#[cfg(test)]
impl EditCoreItem<'_, '_> {
    pub(super) fn jump(&mut self, back: bool, count: usize) {
        let _ = JumpListNavigated::from((self, back, count));
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use bevy_ecs::prelude::World;

    use super::super::history::CheckpointRecorded;
    use super::*;
    use crate::edit::Document;

    #[test]
    fn change_list_stays_bounded_and_navigates_accurately() {
        let text = "a".repeat(MAX_CHANGE_LIST + 80);
        let mut world = World::new();
        let entity = world
            .spawn(Document::from((
                PathBuf::from("changes.txt"),
                "Plain Text".into(),
                text.as_str(),
                EditMode::Insert,
            )))
            .id();
        let mut core = world
            .entity_mut(entity)
            .into_components_mut::<EditCore>()
            .expect("edit core");

        let total = MAX_CHANGE_LIST + 40;
        for offset in 0..total {
            core.set_caret(offset);
            let _ = CheckpointRecorded::from((&mut core, Group::Other));
        }

        assert_eq!(core.navigation.changes.len(), MAX_CHANGE_LIST);
        assert_eq!(core.navigation.change_index, MAX_CHANGE_LIST - 1);
        assert_eq!(
            core.navigation.changes.first(),
            Some(&(total - MAX_CHANGE_LIST))
        );
        assert_eq!(core.navigation.changes.last(), Some(&(total - 1)));

        let _ = ChangeListNavigated::from((&mut core, true, 1));
        assert_eq!(core.primary().head, total - 2);
        let _ = ChangeListNavigated::from((&mut core, true, MAX_CHANGE_LIST + 10));
        assert_eq!(core.primary().head, total - MAX_CHANGE_LIST);
        let _ = ChangeListNavigated::from((&mut core, false, 2));
        assert_eq!(core.primary().head, total - MAX_CHANGE_LIST + 2);
    }

    #[test]
    fn jump_list_stays_bounded_and_preserves_index_across_back_and_forward() {
        let text = "x".repeat(MAX_JUMP_LIST + 80);
        let mut world = World::new();
        let entity = world
            .spawn(Document::from((
                PathBuf::from("jumps.txt"),
                "Plain Text".into(),
                text.as_str(),
                EditMode::Insert,
            )))
            .id();
        let mut core = world
            .entity_mut(entity)
            .into_components_mut::<EditCore>()
            .expect("edit core");

        let total = MAX_JUMP_LIST + 30;
        for offset in 0..total {
            core.set_caret(offset);
            let _ = JumpPushed::from(&mut core);
        }
        assert_eq!(core.navigation.jumps.len(), MAX_JUMP_LIST);
        assert_eq!(core.navigation.jump_index, MAX_JUMP_LIST);

        let final_pos = total + 5;
        core.set_caret(final_pos);
        let _ = JumpListNavigated::from((&mut core, true, 1));
        assert_eq!(core.navigation.jumps.len(), MAX_JUMP_LIST);
        assert_eq!(core.navigation.jump_index, MAX_JUMP_LIST - 2);
        assert_eq!(core.primary().head, total - 1);

        let _ = JumpListNavigated::from((&mut core, false, 1));
        assert_eq!(core.navigation.jump_index, MAX_JUMP_LIST - 1);
        assert_eq!(core.primary().head, final_pos);

        let _ = JumpListNavigated::from((&mut core, true, MAX_JUMP_LIST + 10));
        assert_eq!(core.navigation.jump_index, 0);
        assert_eq!(core.primary().head, total - MAX_JUMP_LIST + 1);
    }
}
