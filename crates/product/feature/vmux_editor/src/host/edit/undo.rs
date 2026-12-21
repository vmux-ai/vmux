use ropey::Rope;

use crate::edit::command::Selection;

#[derive(Clone)]
struct Node {
    rope: Rope,
    selections: Vec<Selection>,
    rev: u64,
    seq: u64,
    parent: Option<usize>,
    children: Vec<usize>,
}

#[derive(bevy_ecs::prelude::Component)]
pub struct History {
    #[allow(unknown_lints, vmux_ecs_ownership)]
    nodes: Vec<Node>,
    current: usize,
    next_seq: u64,
}

pub struct Restored {
    pub rope: Rope,
    pub selections: Vec<Selection>,
    pub rev: u64,
}

impl History {
    pub fn new(rope: Rope, selections: Vec<Selection>, rev: u64) -> Self {
        Self {
            nodes: vec![Node {
                rope,
                selections,
                rev,
                seq: 0,
                parent: None,
                children: Vec::new(),
            }],
            current: 0,
            next_seq: 1,
        }
    }
}

pub struct HistoryPush;

impl From<(&mut History, &Rope, &[Selection], u64)> for HistoryPush {
    fn from((history, rope, selections, rev): (&mut History, &Rope, &[Selection], u64)) -> Self {
        let node = &mut history.nodes[history.current];
        node.rope = rope.clone();
        node.selections = selections.to_vec();
        node.rev = rev;
        let seq = history.next_seq;
        history.next_seq += 1;
        let next = Node {
            rope: rope.clone(),
            selections: selections.to_vec(),
            rev,
            seq,
            parent: Some(history.current),
            children: Vec::new(),
        };
        history.nodes.push(next);
        let index = history.nodes.len() - 1;
        history.nodes[history.current].children.push(index);
        history.current = index;
        Self
    }
}

pub struct HistoryUndo(pub Option<Restored>);

impl From<(&mut History, &Rope, &[Selection], u64)> for HistoryUndo {
    fn from((history, rope, selections, rev): (&mut History, &Rope, &[Selection], u64)) -> Self {
        let node = &mut history.nodes[history.current];
        node.rope = rope.clone();
        node.selections = selections.to_vec();
        node.rev = rev;
        let Some(parent) = history.nodes[history.current].parent else {
            return Self(None);
        };
        history.current = parent;
        let restored = &history.nodes[parent];
        Self(Some(Restored {
            rope: restored.rope.clone(),
            selections: restored.selections.clone(),
            rev: restored.rev,
        }))
    }
}

pub struct HistoryRedo(pub Option<Restored>);

impl From<(&mut History, &Rope, &[Selection], u64)> for HistoryRedo {
    fn from((history, rope, selections, rev): (&mut History, &Rope, &[Selection], u64)) -> Self {
        let node = &mut history.nodes[history.current];
        node.rope = rope.clone();
        node.selections = selections.to_vec();
        node.rev = rev;
        let Some(&child) = history.nodes[history.current].children.last() else {
            return Self(None);
        };
        history.current = child;
        let restored = &history.nodes[child];
        Self(Some(Restored {
            rope: restored.rope.clone(),
            selections: restored.selections.clone(),
            rev: restored.rev,
        }))
    }
}

pub struct HistoryTimeStep(pub Option<Restored>);

impl From<(&mut History, &Rope, &[Selection], u64, bool, usize)> for HistoryTimeStep {
    fn from(
        (history, rope, selections, rev, forward, count): (
            &mut History,
            &Rope,
            &[Selection],
            u64,
            bool,
            usize,
        ),
    ) -> Self {
        let node = &mut history.nodes[history.current];
        node.rope = rope.clone();
        node.selections = selections.to_vec();
        node.rev = rev;
        let mut index = history.current;
        for _ in 0..count.max(1) {
            let seq = history.nodes[index].seq;
            let next = history
                .nodes
                .iter()
                .enumerate()
                .filter(|(_, n)| if forward { n.seq > seq } else { n.seq < seq })
                .min_by_key(|(_, n)| if forward { n.seq } else { u64::MAX - n.seq })
                .map(|(i, _)| i);
            match next {
                Some(next) => index = next,
                None => break,
            }
        }
        if index == history.current {
            return Self(None);
        }
        history.current = index;
        let restored = &history.nodes[index];
        Self(Some(Restored {
            rope: restored.rope.clone(),
            selections: restored.selections.clone(),
            rev: restored.rev,
        }))
    }
}

#[cfg(test)]
mod tests {

    use crate::edit::{Document, EditCommand, EditMode};
    use crate::host::editing::EditRequest;
    use bevy_app::prelude::*;
    use bevy_ecs::prelude::*;

    struct Doc {
        app: App,
        entity: Entity,
    }

    impl Doc {
        fn new(text: &str) -> Self {
            let mut app = App::new();
            app.add_plugins((
                crate::host::editing::document::DocumentPlugin,
                crate::host::editing::input::InputPlugin,
            ));
            let entity = app
                .world_mut()
                .spawn(Document::new(
                    std::path::PathBuf::from("history.txt"),
                    "Plain Text".into(),
                    text,
                    EditMode::Insert,
                ))
                .id();
            Self { app, entity }
        }

        fn text(&self) -> String {
            crate::host::edit::buffer::TextBufferOps(
                self.app
                    .world()
                    .get::<crate::edit::buffer::TextBuffer>(self.entity)
                    .unwrap(),
            )
            .text()
        }

        fn edit(&mut self, next: &str) {
            self.apply(EditCommand::ReplaceText(next.into()));
        }

        fn undo(&mut self) -> bool {
            self.apply(EditCommand::Undo)
        }

        fn redo(&mut self) -> bool {
            self.apply(EditCommand::Redo)
        }

        fn apply(&mut self, command: EditCommand) -> bool {
            let before = self.text();
            EditRequest::new(self.entity, vec![command]).emit_world(self.app.world_mut());
            self.text() != before
        }

        fn time(&mut self, forward: bool, count: usize) -> bool {
            self.apply(EditCommand::UndoTime { forward, count })
        }
    }

    #[test]
    fn undo_and_redo_walk_a_linear_history() {
        let mut doc = Doc::new("a");
        doc.edit("ab");
        doc.edit("abc");

        assert!(doc.undo());
        assert_eq!(doc.text(), "ab");
        assert!(doc.undo());
        assert_eq!(doc.text(), "a");
        assert!(!doc.undo(), "the root has no parent");

        assert!(doc.redo());
        assert_eq!(doc.text(), "ab");
    }

    #[test]
    fn editing_after_an_undo_branches_rather_than_discarding() {
        let mut doc = Doc::new("");
        doc.edit("first");
        doc.undo();
        doc.edit("second");

        doc.undo();
        assert_eq!(doc.text(), "");
        doc.redo();
        assert_eq!(doc.text(), "second", "redo follows the newest branch");
    }

    #[test]
    fn time_travel_reaches_an_abandoned_branch() {
        let mut doc = Doc::new("");
        doc.edit("first");
        doc.undo();
        doc.edit("second");

        assert!(doc.time(false, 1));
        assert_eq!(doc.text(), "first", "g- reaches what redo cannot");
        assert!(doc.time(true, 1));
        assert_eq!(doc.text(), "second");
    }

    #[test]
    fn time_travel_takes_a_count_and_stops_at_the_ends() {
        let mut doc = Doc::new("0");
        doc.edit("1");
        doc.edit("2");
        assert!(doc.time(false, 2));
        assert_eq!(doc.text(), "0");
        assert!(!doc.time(false, 1), "already at the oldest state");
    }
}
