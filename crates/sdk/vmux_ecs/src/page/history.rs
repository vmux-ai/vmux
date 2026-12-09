use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::{
    Component, Entity, IntoScheduleConfigs, Message, MessageReader, MessageWriter, Query,
};

pub(crate) struct HostHistoryPlugin;

impl Plugin for HostHistoryPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<HostHistoryStep>()
            .add_message::<HostHistoryObserve>()
            .add_message::<HostHistoryTraversed>()
            .configure_sets(
                Update,
                (
                    HostHistorySet::Step,
                    HostHistorySet::Apply,
                    HostHistorySet::Record,
                    HostHistorySet::Commit,
                )
                    .chain(),
            )
            .add_systems(Update, step.in_set(HostHistorySet::Step))
            .add_systems(Update, observe.in_set(HostHistorySet::Commit));
    }
}

#[crate::system_set]
pub enum HostHistorySet {
    Step,
    Apply,
    Record,
    Commit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HostHistoryDelta {
    Back,
    Forward,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct HostHistoryEntry {
    pub url: String,
    pub top_line: u32,
}

#[derive(Component, Clone, Debug, Default)]
pub struct HostHistory {
    entries: Vec<HostHistoryEntry>,
    cursor: usize,
}

impl HostHistory {
    pub const CAPACITY: usize = 50;
}

pub struct HostHistoryOps<'a>(pub &'a HostHistory);

impl HostHistoryOps<'_> {
    pub fn can_go_back(&self) -> bool {
        self.0.cursor > 0
    }

    pub fn can_go_forward(&self) -> bool {
        self.0.cursor + 1 < self.0.entries.len()
    }

    pub fn can_step(&self, delta: HostHistoryDelta) -> bool {
        match delta {
            HostHistoryDelta::Back => self.can_go_back(),
            HostHistoryDelta::Forward => self.can_go_forward(),
        }
    }

    pub fn showing(&self, url: &str, top_line: u32) -> bool {
        let Some(current) = self.0.entries.get(self.0.cursor) else {
            return false;
        };
        current.url == url && current.top_line == top_line
    }
}

#[derive(Message, Clone, Debug)]
pub struct HostHistoryObserve {
    pub webview: Entity,
    pub url: String,
    pub top_line: u32,
}

#[derive(Message, Clone, Copy, Debug)]
pub struct HostHistoryStep {
    pub webview: Entity,
    pub delta: HostHistoryDelta,
}

#[derive(Message, Clone, Debug)]
pub struct HostHistoryTraversed {
    pub webview: Entity,
    pub entry: HostHistoryEntry,
}

fn observe(
    mut observations: MessageReader<HostHistoryObserve>,
    mut histories: Query<&mut HostHistory>,
) {
    for observation in observations.read() {
        let Ok(mut history) = histories.get_mut(observation.webview) else {
            continue;
        };
        let cursor = history.cursor;
        if let Some(current) = history.entries.get_mut(cursor)
            && current.url == observation.url
        {
            current.top_line = observation.top_line;
            continue;
        }
        history.entries.truncate(cursor + 1);
        history.entries.push(HostHistoryEntry {
            url: observation.url.clone(),
            top_line: observation.top_line,
        });
        history.cursor = history.entries.len() - 1;
        let overflow = history.entries.len().saturating_sub(HostHistory::CAPACITY);
        if overflow == 0 {
            continue;
        }
        history.entries.drain(..overflow);
        history.cursor -= overflow;
    }
}

fn step(
    mut steps: MessageReader<HostHistoryStep>,
    mut histories: Query<&mut HostHistory>,
    mut traversed: MessageWriter<HostHistoryTraversed>,
) {
    for step in steps.read() {
        let Ok(mut history) = histories.get_mut(step.webview) else {
            continue;
        };
        match step.delta {
            HostHistoryDelta::Back => {
                if !HostHistoryOps(&history).can_go_back() {
                    continue;
                }
                history.cursor -= 1;
            }
            HostHistoryDelta::Forward => {
                if !HostHistoryOps(&history).can_go_forward() {
                    continue;
                }
                history.cursor += 1;
            }
        }
        let Some(entry) = history.entries.get(history.cursor).cloned() else {
            continue;
        };
        traversed.write(HostHistoryTraversed {
            webview: step.webview,
            entry,
        });
    }
}

#[cfg(test)]
mod host_history_tests {
    use bevy_ecs::message::Messages;

    use super::*;

    struct HistoryHarness {
        app: App,
        owner: Entity,
    }

    impl HostHistory {
        fn url(&self) -> &str {
            self.entries[self.cursor].url.as_str()
        }
    }

    impl HistoryHarness {
        fn new(urls: &[&str]) -> Self {
            let mut app = App::new();
            app.add_plugins(HostHistoryPlugin);
            let owner = app.world_mut().spawn(HostHistory::default()).id();
            let mut harness = Self { app, owner };
            for url in urls {
                harness.observe(url, 0);
            }
            harness
        }

        fn history(&self) -> &HostHistory {
            self.app.world().get::<HostHistory>(self.owner).unwrap()
        }

        fn observe(&mut self, url: &str, top_line: u32) {
            self.app.world_mut().write_message(HostHistoryObserve {
                webview: self.owner,
                url: url.to_string(),
                top_line,
            });
            self.app.update();
        }

        fn step(&mut self, delta: HostHistoryDelta) -> Option<HostHistoryEntry> {
            self.app.world_mut().write_message(HostHistoryStep {
                webview: self.owner,
                delta,
            });
            self.app.update();
            self.app
                .world_mut()
                .resource_mut::<Messages<HostHistoryTraversed>>()
                .drain()
                .last()
                .map(|traversed| traversed.entry)
        }
    }

    #[test]
    fn a_repeat_of_the_current_url_does_not_add_an_entry() {
        let mut harness = HistoryHarness::new(&["a", "b"]);
        harness.observe("b", 42);

        assert!(!HostHistoryOps(harness.history()).can_go_forward());
        assert_eq!(harness.history().url(), "b");
        harness.step(HostHistoryDelta::Back).expect("a is behind b");
        assert_eq!(harness.history().url(), "a");
        assert!(!HostHistoryOps(harness.history()).can_go_back());
    }

    #[test]
    fn going_back_restores_the_scroll_position_the_entry_was_left_at() {
        let mut harness = HistoryHarness::new(&[]);
        harness.observe("a", 0);
        harness.observe("a", 120);
        harness.observe("b", 0);

        let entry = harness.step(HostHistoryDelta::Back).expect("a is behind b");

        assert_eq!(entry.top_line, 120);
    }

    #[test]
    fn a_new_visit_drops_everything_ahead_of_the_cursor() {
        let mut harness = HistoryHarness::new(&["a", "b", "c"]);
        harness.step(HostHistoryDelta::Back);
        harness.step(HostHistoryDelta::Back);

        harness.observe("d", 0);

        assert!(!HostHistoryOps(harness.history()).can_go_forward());
        assert_eq!(harness.history().url(), "d");
        harness.step(HostHistoryDelta::Back);
        assert_eq!(harness.history().url(), "a");
    }

    #[test]
    fn the_oldest_entries_fall_off_once_the_stack_is_full() {
        let urls: Vec<String> = (0..HostHistory::CAPACITY + 10)
            .map(|n| n.to_string())
            .collect();
        let mut harness = HistoryHarness::new(&[]);
        for url in &urls {
            harness.observe(url, 0);
        }

        assert_eq!(harness.history().entries.len(), HostHistory::CAPACITY);
        assert_eq!(harness.history().url(), urls.last().unwrap());
        for _ in 0..HostHistory::CAPACITY {
            harness.step(HostHistoryDelta::Back);
        }
        assert_eq!(
            harness.history().url(),
            urls[urls.len() - HostHistory::CAPACITY]
        );
    }

    #[test]
    fn a_step_past_either_end_reports_nothing_and_stays_put() {
        let mut harness = HistoryHarness::new(&["a"]);

        assert!(harness.step(HostHistoryDelta::Back).is_none());
        assert!(harness.step(HostHistoryDelta::Forward).is_none());
        assert_eq!(harness.history().url(), "a");
    }

    #[test]
    fn a_step_names_the_webview_whose_history_moved() {
        let mut app = App::new();
        app.add_plugins(HostHistoryPlugin);
        let owner = app.world_mut().spawn(HostHistory::default()).id();
        for url in ["a", "b"] {
            app.world_mut().write_message(HostHistoryObserve {
                webview: owner,
                url: url.to_string(),
                top_line: 0,
            });
            app.update();
        }
        let stranger = app.world_mut().spawn_empty().id();
        app.world_mut().write_message(HostHistoryStep {
            webview: stranger,
            delta: HostHistoryDelta::Back,
        });
        app.world_mut().write_message(HostHistoryStep {
            webview: owner,
            delta: HostHistoryDelta::Back,
        });

        app.update();

        let messages = app.world().resource::<Messages<HostHistoryTraversed>>();
        let mut cursor = messages.get_cursor();
        let traversed: Vec<_> = cursor.read(messages).collect();
        assert_eq!(traversed.len(), 1);
        assert_eq!(traversed[0].webview, owner);
        assert_eq!(traversed[0].entry.url, "a");
    }
}
