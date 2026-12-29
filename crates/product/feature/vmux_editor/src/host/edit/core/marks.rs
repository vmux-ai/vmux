use super::*;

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

impl EditCoreItem<'_, '_> {
    pub(crate) fn set_mark(&mut self, name: char) -> (bool, Option<RegisterValue>) {
        let head = self.primary().head;
        self.navigation.marks.insert(name, head);
        (false, None)
    }

    pub(crate) fn goto_mark(
        &mut self,
        name: char,
        linewise: bool,
    ) -> (bool, Option<RegisterValue>) {
        if let Some(&at) = self.navigation.marks.get(&name) {
            let at = at.min(CharLen::from(&self.buffer.rope).0);
            self.push_jump();
            let target = if linewise {
                self.first_non_blank(at)
            } else {
                at
            };
            if self.mode.value.is_visual() {
                self.set_head(target);
            } else {
                self.set_caret(target);
            }
        }
        (false, None)
    }

    pub(crate) fn jump_list(&mut self, back: bool, count: usize) -> (bool, Option<RegisterValue>) {
        let here = self.primary().head;
        if let Some(at) = JumpStepped::from((&mut *self.navigation, here, back, count)).0 {
            self.set_caret(at.min(CharLen::from(&self.buffer.rope).0));
        }
        (false, None)
    }

    pub(crate) fn change_list(
        &mut self,
        back: bool,
        count: usize,
    ) -> (bool, Option<RegisterValue>) {
        if !self.navigation.changes.is_empty() {
            let last = self.navigation.changes.len() - 1;
            self.navigation.change_index = if back {
                self.navigation.change_index.saturating_sub(count.max(1))
            } else {
                (self.navigation.change_index + count.max(1)).min(last)
            };
            let at = self.navigation.changes[self.navigation.change_index.min(last)];
            self.set_caret(at.min(CharLen::from(&self.buffer.rope).0));
        }
        (false, None)
    }

    pub(super) fn push_jump(&mut self) {
        let at = self.primary().head;
        let _ = JumpRecorded::from((&mut *self.navigation, at));
    }

    #[cfg(test)]
    pub(super) fn jump(&mut self, back: bool, count: usize) {
        let _ = self.jump_list(back, count);
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use bevy_ecs::prelude::World;

    use super::*;
    use crate::edit::Document;

    #[test]
    fn change_list_stays_bounded_and_navigates_accurately() {
        let text = "a".repeat(MAX_CHANGE_LIST + 80);
        let mut world = World::new();
        let entity = world
            .spawn(Document::new(
                PathBuf::from("changes.txt"),
                "Plain Text".into(),
                &text,
                EditMode::Insert,
            ))
            .id();
        let mut core = world
            .entity_mut(entity)
            .into_components_mut::<EditCore>()
            .expect("edit core");

        let total = MAX_CHANGE_LIST + 40;
        for offset in 0..total {
            core.set_caret(offset);
            core.checkpoint(Group::Other);
        }

        assert_eq!(core.navigation.changes.len(), MAX_CHANGE_LIST);
        assert_eq!(core.navigation.change_index, MAX_CHANGE_LIST - 1);
        assert_eq!(
            core.navigation.changes.first(),
            Some(&(total - MAX_CHANGE_LIST))
        );
        assert_eq!(core.navigation.changes.last(), Some(&(total - 1)));

        core.change_list(true, 1);
        assert_eq!(core.primary().head, total - 2);
        core.change_list(true, MAX_CHANGE_LIST + 10);
        assert_eq!(core.primary().head, total - MAX_CHANGE_LIST);
        core.change_list(false, 2);
        assert_eq!(core.primary().head, total - MAX_CHANGE_LIST + 2);
    }

    #[test]
    fn jump_list_stays_bounded_and_preserves_index_across_back_and_forward() {
        let text = "x".repeat(MAX_JUMP_LIST + 80);
        let mut world = World::new();
        let entity = world
            .spawn(Document::new(
                PathBuf::from("jumps.txt"),
                "Plain Text".into(),
                &text,
                EditMode::Insert,
            ))
            .id();
        let mut core = world
            .entity_mut(entity)
            .into_components_mut::<EditCore>()
            .expect("edit core");

        let total = MAX_JUMP_LIST + 30;
        for offset in 0..total {
            core.set_caret(offset);
            core.push_jump();
        }
        assert_eq!(core.navigation.jumps.len(), MAX_JUMP_LIST);
        assert_eq!(core.navigation.jump_index, MAX_JUMP_LIST);

        let final_pos = total + 5;
        core.set_caret(final_pos);
        core.jump_list(true, 1);
        assert_eq!(core.navigation.jumps.len(), MAX_JUMP_LIST);
        assert_eq!(core.navigation.jump_index, MAX_JUMP_LIST - 2);
        assert_eq!(core.primary().head, total - 1);

        core.jump_list(false, 1);
        assert_eq!(core.navigation.jump_index, MAX_JUMP_LIST - 1);
        assert_eq!(core.primary().head, final_pos);

        core.jump_list(true, MAX_JUMP_LIST + 10);
        assert_eq!(core.navigation.jump_index, 0);
        assert_eq!(core.primary().head, total - MAX_JUMP_LIST + 1);
    }
}
