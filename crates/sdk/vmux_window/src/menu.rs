use std::ffi::c_void;
use std::ops::Deref;
use std::task::Waker;

use bevy_app::{App, Plugin, PreUpdate, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::JobWake;
use vmux_ecs::channel::{ChannelReceiver, ChannelSender};

pub use action::{MenuActionPlugin, Selected};
#[cfg(feature = "menu-native")]
pub use native::NativeMenuPlugin;
pub use vmux_macro::menu;

#[doc(hidden)]
pub mod macro_support {
    pub use bevy_ecs::prelude::{ChildOf, Commands, Component, Entity};
}

#[cfg(feature = "menu-native")]
pub(crate) mod accelerator;
mod action;
#[cfg(feature = "menu-native")]
pub(crate) mod native;

pub struct MenuPlugin;

impl Plugin for MenuPlugin {
    fn build(&self, app: &mut App) {
        if !app.world().contains_resource::<EventSender>() {
            let (sender, receiver) = ChannelSender::unbounded();
            app.insert_resource(EventSender(EventQueue { sender }));
            app.world_mut()
                .spawn((Name::new("Menu event inbox"), EventInbox(receiver.0)));
        }
        app.add_message::<Selection>()
            .configure_sets(
                Update,
                (MenuSet::Forward, MenuSet::Dispatch, MenuSet::Cleanup).chain(),
            )
            .add_systems(PreUpdate, (sync_job_wake, sync_wake))
            .add_systems(
                Update,
                (
                    forward_events
                        .in_set(MenuSet::Forward)
                        .in_set(ForwardEventsSet),
                    cleanup_transient.in_set(MenuSet::Cleanup),
                ),
            );
    }
}

#[vmux_macro::system_set]
pub(crate) struct ForwardEventsSet;

#[vmux_macro::system_set]
pub enum MenuSet {
    Forward,
    Dispatch,
    Cleanup,
}

#[derive(Resource, Clone)]
pub struct MenuWake(pub Waker);

#[derive(Clone)]
pub struct EventQueue {
    pub sender: ChannelSender<String>,
}

impl Deref for EventQueue {
    type Target = ChannelSender<String>;

    fn deref(&self) -> &Self::Target {
        &self.sender
    }
}

#[derive(Resource, Clone)]
pub struct EventSender(pub EventQueue);

impl Deref for EventSender {
    type Target = EventQueue;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

#[derive(Component)]
struct EventInbox(ChannelReceiver<String>);

#[derive(Component, Default, Clone, Copy, Debug, PartialEq, Eq)]
pub struct MenuBar;

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct NativeMenuWindow(pub isize);

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct Submenu {
    pub title: String,
    pub enabled: bool,
}

impl From<String> for Submenu {
    fn from(title: String) -> Self {
        Self {
            title,
            enabled: true,
        }
    }
}

impl From<&str> for Submenu {
    fn from(title: &str) -> Self {
        Self::from(title.to_string())
    }
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub id: Option<String>,
    pub label: String,
    pub enabled: bool,
    pub accelerator: Option<String>,
}

#[derive(Component, Default, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Separator;

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Predefined {
    About,
    Undo,
    Redo,
    Cut,
    Copy,
    Paste,
    SelectAll,
    Minimize,
    Maximize,
    Fullscreen,
    Hide,
    HideOthers,
    ShowAll,
    CloseWindow,
    Quit,
    Services,
    BringAllToFront,
}

#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub struct About {
    pub name: Option<String>,
    pub version: Option<String>,
    pub short_version: Option<String>,
    pub copyright: Option<String>,
    pub license: Option<String>,
    pub website: Option<String>,
    pub comments: Option<String>,
    pub credits: Option<String>,
}

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct ContextMenu {
    pub view: usize,
}

impl From<*mut c_void> for ContextMenu {
    fn from(view: *mut c_void) -> Self {
        Self {
            view: view as usize,
        }
    }
}

#[derive(Component, Default, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Transient;

#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Selection(pub Entity);

fn sync_job_wake(
    job_wake: Option<Res<JobWake>>,
    menu_wake: Option<Res<MenuWake>>,
    mut commands: Commands,
) {
    let Some(job_wake) = job_wake else {
        return;
    };
    if menu_wake
        .as_ref()
        .is_some_and(|current| current.0.will_wake(&job_wake.0))
    {
        return;
    }
    commands.insert_resource(MenuWake(job_wake.0.clone()));
}

fn sync_wake(wake: Option<Res<MenuWake>>, sender: Res<EventSender>) {
    let Some(wake) = wake else {
        return;
    };
    if wake.is_changed() || sender.is_changed() {
        sender.0.sender.bind_waker(wake.0.clone());
    }
}

fn forward_events(
    inbox: Query<&EventInbox>,
    entries: Query<(Entity, &Entry)>,
    mut selections: MessageWriter<Selection>,
) {
    let Ok(inbox) = inbox.single() else {
        return;
    };
    for event_id in inbox.0.drain() {
        let selected = entries
            .iter()
            .find_map(|(entity, entry)| (entry.id.as_deref() == Some(&event_id)).then_some(entity));
        if let Some(entity) = selected {
            selections.write(Selection(entity));
        }
    }
}

fn cleanup_transient(
    mut selections: MessageReader<Selection>,
    transient: Query<(), With<Transient>>,
    parents: Query<&ChildOf>,
    contexts: Query<(), With<ContextMenu>>,
    mut commands: Commands,
) {
    for selection in selections.read() {
        if !transient.contains(selection.0) {
            continue;
        }
        let mut target = selection.0;
        let mut cursor = selection.0;
        while let Ok(parent) = parents.get(cursor) {
            cursor = parent.parent();
            if contexts.contains(cursor) {
                target = cursor;
                break;
            }
        }
        commands.entity(target).try_despawn();
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::task::Wake;

    use super::*;

    struct WakeCounter(AtomicUsize);

    impl WakeCounter {
        fn new() -> Arc<Self> {
            Arc::new(Self(AtomicUsize::new(0)))
        }

        fn count(&self) -> usize {
            self.0.load(Ordering::Acquire)
        }
    }

    impl Wake for WakeCounter {
        fn wake(self: Arc<Self>) {
            self.0.fetch_add(1, Ordering::AcqRel);
        }

        fn wake_by_ref(self: &Arc<Self>) {
            self.0.fetch_add(1, Ordering::AcqRel);
        }
    }

    #[derive(Resource, Default)]
    struct RecordedSelections(Vec<Entity>);

    fn record_selections(
        mut selections: MessageReader<Selection>,
        mut recorded: ResMut<RecordedSelections>,
    ) {
        for selection in selections.read() {
            recorded.0.push(selection.0);
        }
    }

    #[vmux_window::menu::menu(standard_edit = "Edit")]
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum SampleMenu {
        #[submenu("App")]
        #[predefined(about)]
        #[separator]
        #[item("Quit App", id = "sample_quit", accelerator = "super+q")]
        Quit,
        #[submenu("File > Recent")]
        #[item("Open...", accelerator = "super+o")]
        Open,
    }

    #[derive(Resource, Default)]
    struct RecordedActions(Vec<SampleMenu>);

    fn record_actions(
        mut actions: MessageReader<Selected<SampleMenu>>,
        mut recorded: ResMut<RecordedActions>,
    ) {
        for Selected(action) in actions.read() {
            recorded.0.push(*action);
        }
    }

    #[test]
    fn event_sender_wakes_and_forwards_selection_in_order() {
        let mut app = App::new();
        let wakes = WakeCounter::new();
        app.add_plugins(MenuPlugin)
            .insert_resource(MenuWake(Waker::from(Arc::clone(&wakes))))
            .init_resource::<RecordedSelections>()
            .add_systems(Update, record_selections.in_set(MenuSet::Dispatch));

        let bar = app.world_mut().spawn(MenuBar).id();
        let file = app
            .world_mut()
            .spawn((Submenu::from("File"), ChildOf(bar)))
            .id();
        let open = app
            .world_mut()
            .spawn((
                Entry {
                    id: Some("file_open".into()),
                    label: "Open".into(),
                    enabled: true,
                    accelerator: Some("super+o".into()),
                },
                ChildOf(file),
            ))
            .id();
        let transient = app
            .world_mut()
            .spawn((
                Entry {
                    id: Some("ctx_ephemeral".into()),
                    label: "Ephemeral".into(),
                    enabled: true,
                    accelerator: None,
                },
                Transient,
            ))
            .id();

        app.update();
        let sender = app.world().resource::<EventSender>().clone();
        let _ = sender.send("file_open".into());
        let _ = sender.send("unknown_id".into());
        let _ = sender.send("ctx_ephemeral".into());
        assert_eq!(wakes.count(), 3);

        app.update();
        assert_eq!(
            app.world().resource::<RecordedSelections>().0,
            vec![open, transient]
        );
        assert!(app.world().get_entity(open).is_ok());
        assert!(app.world().get_entity(transient).is_err());
    }

    #[test]
    fn declarative_menu_macro_spawns_tree_and_dispatches_typed_actions() {
        let mut app = App::new();
        app.add_plugins((
            MenuPlugin,
            SampleMenu::PLUGIN.with_about(About {
                name: Some("Sample".into()),
                version: Some("1.0.0".into()),
                ..Default::default()
            }),
        ))
        .init_resource::<RecordedActions>()
        .add_systems(Update, record_actions.in_set(MenuSet::Dispatch));

        app.update();

        let world = app.world_mut();
        let about = world.query::<&About>().single(world).unwrap();
        assert_eq!(about.name.as_deref(), Some("Sample"));
        let predefined_count = world.query::<&Predefined>().iter(world).count();
        assert_eq!(predefined_count, 7);

        let sender = app.world().resource::<EventSender>().clone();
        let _ = sender.send(SampleMenu::Open.into());
        let _ = sender.send(SampleMenu::Quit.into());

        app.update();
        assert_eq!(
            app.world().resource::<RecordedActions>().0,
            vec![SampleMenu::Open, SampleMenu::Quit]
        );
    }

    #[test]
    fn mirrors_job_wake_into_menu_wake_and_updates_when_replaced() {
        let mut app = App::new();
        app.add_plugins(MenuPlugin);
        app.update();
        assert!(app.world().get_resource::<MenuWake>().is_none());

        let first = WakeCounter::new();
        app.insert_resource(JobWake(Waker::from(Arc::clone(&first))));
        app.update();
        app.world().resource::<MenuWake>().0.wake_by_ref();
        assert_eq!(first.count(), 1);

        let second = WakeCounter::new();
        app.insert_resource(JobWake(Waker::from(Arc::clone(&second))));
        app.update();
        app.world().resource::<MenuWake>().0.wake_by_ref();
        assert_eq!(first.count(), 1);
        assert_eq!(second.count(), 1);
    }
}
