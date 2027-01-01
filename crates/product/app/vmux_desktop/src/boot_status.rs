use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::relationship::Relationship;
use bevy_log::prelude::*;
use bevy_state::app::StatesPlugin;
use bevy_state::prelude::*;
use bevy_window::prelude::*;
use std::time::{Duration, Instant};
use vmux_contract::store::WorkspaceRestore;
use vmux_ecs::page::PageReady;
use vmux_ecs::time::{Clock, Deadline, DeadlinePlugin};
use vmux_shell::cef::LayoutCef;
use vmux_shell::space::Space;
use vmux_shell::stack::Stack;

pub struct BootStatusPlugin;

struct SplashTimeout;

impl Plugin for BootStatusPlugin {
    fn build(&self, app: &mut App) {
        app.init_state::<BootPhase>()
            .add_plugins(DeadlinePlugin::<SplashTimeout>::default())
            .add_systems(Startup, spawn)
            .add_systems(PreUpdate, (update_page_counts, update).chain())
            .add_systems(OnEnter(BootPhase::RestoringSpace), log_phase)
            .add_systems(OnEnter(BootPhase::LoadingInterface), log_phase)
            .add_systems(OnEnter(BootPhase::LoadingPages), log_phase)
            .add_systems(
                Update,
                log_page_progress.run_if(in_state(BootPhase::LoadingPages)),
            )
            .add_systems(
                Last,
                (arm_deadline, request_dismissal)
                    .chain()
                    .in_set(SplashRequestSet)
                    .after(WindowRevealSet)
                    .run_if(not(on_message::<AppExit>)),
            );
    }

    fn finish(&self, app: &mut App) {
        assert!(
            app.is_plugin_added::<StatesPlugin>(),
            "BootStatusPlugin requires StatesPlugin"
        );
    }
}

fn spawn(mut commands: Commands) {
    commands.spawn((Name::new("Boot status"), SplashStatus::default()));
}

#[derive(States, Default, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BootPhase {
    #[default]
    Starting,
    RestoringSpace,
    LoadingInterface,
    LoadingPages,
}

#[derive(Component, Default)]
#[require(PageCounts)]
pub struct SplashStatus {
    pub reveal_ready: bool,
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct SplashRequestSet;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct WindowRevealSet;

#[derive(Component)]
pub(super) struct PresentedAt(pub(super) Instant);

#[derive(Component)]
pub(super) struct Dismissal;

#[derive(Component)]
pub(super) struct Closed;

#[derive(Component, Default)]
pub(super) struct PageCounts {
    pub(super) ready: usize,
    pub(super) total: usize,
}

#[derive(Clone, Copy)]
pub(super) struct BootStatusText {
    pub(super) phase: BootPhase,
    pub(super) ready: usize,
    pub(super) total: usize,
}

impl From<BootStatusText> for String {
    fn from(text: BootStatusText) -> Self {
        match text.phase {
            BootPhase::Starting => "Starting...".to_string(),
            BootPhase::RestoringSpace => "Restoring space...".to_string(),
            BootPhase::LoadingInterface => "Loading interface...".to_string(),
            BootPhase::LoadingPages => format!("Loading page {}/{}...", text.ready, text.total),
        }
    }
}

fn update_page_counts(
    mut pages: Single<&mut PageCounts>,
    _restore: Single<&WorkspaceRestore>,
    stacks: Query<(Entity, Option<&Children>), With<Stack>>,
    ready_pages: Query<(), With<PageReady>>,
    child_of: Query<&ChildOf>,
    spaces: Query<Has<vmux_ecs::Active>, With<Space>>,
) {
    let mut total = 0;
    let mut ready = 0;
    for (stack, children) in &stacks {
        let mut entity = stack;
        let active = loop {
            if let Ok(active) = spaces.get(entity) {
                break active;
            }
            match child_of.get(entity) {
                Ok(parent) => entity = parent.get(),
                Err(_) => break true,
            }
        };
        if !active {
            continue;
        }
        if let Some(children) = children.filter(|children| !children.is_empty()) {
            total += 1;
            if children.iter().any(|entity| ready_pages.contains(entity)) {
                ready += 1;
            }
        }
    }
    if pages.total != total || pages.ready != ready {
        pages.total = total;
        pages.ready = ready;
    }
}

fn update(
    state: Single<(&mut SplashStatus, &PageCounts)>,
    restore: Single<&WorkspaceRestore>,
    layout: Query<(), (With<LayoutCef>, With<PageReady>)>,
    current_phase: Res<State<BootPhase>>,
    mut next_phase: ResMut<NextState<BootPhase>>,
) {
    let (mut status, pages) = state.into_inner();
    let layout_ready = !layout.is_empty();
    let phase = if layout_ready && pages.total > 0 {
        BootPhase::LoadingPages
    } else if layout_ready || restore.complete {
        BootPhase::LoadingInterface
    } else if restore.store_present {
        BootPhase::RestoringSpace
    } else {
        BootPhase::Starting
    };
    if *current_phase.get() != phase {
        next_phase.set(phase);
    }
    if layout_ready && !status.reveal_ready {
        status.reveal_ready = true;
    }
}

fn log_phase(phase: Res<State<BootPhase>>, pages: Option<Single<&PageCounts>>) {
    let (ready, total) = pages
        .map(|counts| (counts.ready, counts.total))
        .unwrap_or((0, 0));
    info!(
        "boot: {}",
        String::from(BootStatusText {
            phase: *phase.get(),
            ready,
            total,
        })
    );
}

fn log_page_progress(
    pages: Populated<&PageCounts, Changed<PageCounts>>,
    phase: Res<State<BootPhase>>,
) {
    if phase.is_changed() {
        return;
    }
    for counts in &pages {
        info!(
            "boot: {}",
            String::from(BootStatusText {
                phase: *phase.get(),
                ready: counts.ready,
                total: counts.total,
            })
        );
    }
}

fn arm_deadline(
    panels: Query<
        (Entity, &PresentedAt),
        (
            With<SplashStatus>,
            Without<Deadline<SplashTimeout>>,
            Without<Dismissal>,
            Without<Closed>,
        ),
    >,
    mut commands: Commands,
) {
    for (owner, presented) in &panels {
        let deadline = presented.0 + Duration::from_secs(20);
        commands
            .entity(owner)
            .insert(Deadline::<SplashTimeout>::from(deadline));
    }
}

fn request_dismissal(
    mut panels: Query<
        (Entity, &PresentedAt, &mut SplashStatus),
        (Without<Dismissal>, Without<Closed>),
    >,
    windows: Query<&Window, With<bevy_window::PrimaryWindow>>,
    clock: Res<Clock>,
    wake: Option<Res<vmux_ecs::JobWake>>,
    mut commands: Commands,
) {
    let visible = windows.single().is_ok_and(|window| window.visible);
    for (owner, presented, mut status) in &mut panels {
        let forced = !visible && &*clock - presented.0 >= Duration::from_secs(20);
        if !visible && !forced {
            continue;
        }
        if forced {
            warn!("splash: window did not reveal within timeout; dismissing splash");
            status.reveal_ready = true;
            if let Some(wake) = wake.as_deref() {
                wake.0.wake_by_ref();
            }
        }
        commands
            .entity(owner)
            .insert(Dismissal)
            .remove::<Deadline<SplashTimeout>>();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy_app::prelude::App;
    use bevy_ecs::prelude::{ChildOf, Entity, With};
    use bevy_window::prelude::Window;
    use std::sync::mpsc;
    use vmux_ecs::time::{ClockAdvanced, TimePlugin};
    use vmux_test::JobWake as TestJobWake;

    struct Fixture {
        app: App,
        wake: mpsc::Receiver<()>,
        status: Entity,
        restore: Entity,
        window: Entity,
    }

    impl Fixture {
        fn new() -> Self {
            let mut app = App::new();
            let (job_wake, wake) = TestJobWake::channel(1);
            app.add_plugins((StatesPlugin, TimePlugin, BootStatusPlugin))
                .insert_resource(job_wake);
            let restore = app.world_mut().spawn(WorkspaceRestore::default()).id();
            let window = app
                .world_mut()
                .spawn((
                    Window {
                        visible: false,
                        ..Default::default()
                    },
                    bevy_window::PrimaryWindow,
                ))
                .id();
            app.update();
            let mut statuses = app
                .world_mut()
                .query_filtered::<Entity, With<SplashStatus>>();
            let status = statuses.single(app.world()).unwrap();
            Self {
                app,
                wake,
                status,
                restore,
                window,
            }
        }

        fn status(&self) -> &SplashStatus {
            self.app.world().get::<SplashStatus>(self.status).unwrap()
        }

        fn phase(&self) -> BootPhase {
            *self.app.world().resource::<State<BootPhase>>().get()
        }

        fn counts(&self) -> (usize, usize) {
            let pages = self.app.world().get::<PageCounts>(self.status).unwrap();
            (pages.ready, pages.total)
        }

        fn requested(&self) -> bool {
            self.app.world().get::<Dismissal>(self.status).is_some()
        }

        fn acknowledge(&mut self) {
            assert!(self.requested());
            self.app
                .world_mut()
                .entity_mut(self.status)
                .insert(Closed)
                .remove::<Dismissal>();
        }
    }

    #[test]
    fn production_boot_owner_tracks_restore_layout_and_pending_pages() {
        let mut fixture = Fixture::new();
        assert_eq!(fixture.phase(), BootPhase::Starting);
        assert!(!fixture.status().reveal_ready);
        fixture
            .app
            .world_mut()
            .get_mut::<WorkspaceRestore>(fixture.restore)
            .unwrap()
            .store_present = true;
        fixture.app.update();
        assert_eq!(fixture.phase(), BootPhase::RestoringSpace);
        fixture
            .app
            .world_mut()
            .get_mut::<WorkspaceRestore>(fixture.restore)
            .unwrap()
            .complete = true;
        fixture.app.update();
        assert_eq!(fixture.phase(), BootPhase::LoadingInterface);
        fixture.app.world_mut().spawn((LayoutCef, PageReady {}));
        let stack = fixture.app.world_mut().spawn(Stack::default()).id();
        let page = fixture.app.world_mut().spawn(ChildOf(stack)).id();
        fixture.app.update();
        assert_eq!(fixture.phase(), BootPhase::LoadingPages);
        assert_eq!(fixture.counts(), (0, 1));
        assert!(fixture.status().reveal_ready);
        fixture
            .app
            .world_mut()
            .entity_mut(page)
            .insert(PageReady {});
        fixture.app.update();
        assert_eq!(fixture.phase(), BootPhase::LoadingPages);
        assert_eq!(fixture.counts(), (1, 1));
    }

    #[test]
    fn production_counts_only_the_active_space_and_uses_its_current_pages() {
        let mut fixture = Fixture::new();
        fixture.app.world_mut().spawn((LayoutCef, PageReady {}));
        let first = fixture
            .app
            .world_mut()
            .spawn((Space, vmux_ecs::Active))
            .id();
        let second = fixture.app.world_mut().spawn(Space).id();
        let first_stack = fixture
            .app
            .world_mut()
            .spawn((Stack::default(), ChildOf(first)))
            .id();
        let second_stack = fixture
            .app
            .world_mut()
            .spawn((Stack::default(), ChildOf(second)))
            .id();
        fixture.app.world_mut().spawn(ChildOf(first_stack));
        fixture
            .app
            .world_mut()
            .spawn((PageReady {}, ChildOf(second_stack)));
        fixture.app.update();
        assert_eq!(fixture.phase(), BootPhase::LoadingPages);
        assert_eq!(fixture.counts(), (0, 1));
        fixture
            .app
            .world_mut()
            .entity_mut(first)
            .remove::<vmux_ecs::Active>();
        fixture
            .app
            .world_mut()
            .entity_mut(second)
            .insert(vmux_ecs::Active);
        fixture.app.update();
        assert_eq!(fixture.phase(), BootPhase::LoadingPages);
        assert_eq!(fixture.counts(), (1, 1));
    }

    #[test]
    fn visible_window_requests_one_fade_without_waiting_for_page_readiness() {
        let mut fixture = Fixture::new();
        fixture
            .app
            .world_mut()
            .entity_mut(fixture.status)
            .insert(PresentedAt(Instant::now()));
        fixture.app.update();
        assert!(!fixture.requested());
        fixture
            .app
            .world_mut()
            .get_mut::<Window>(fixture.window)
            .unwrap()
            .visible = true;
        fixture.app.update();
        assert!(fixture.requested());
        fixture.app.update();
        assert!(fixture.requested());
        fixture.acknowledge();
        fixture.app.update();
        assert!(!fixture.requested());
    }

    #[test]
    fn hidden_window_requests_one_forced_dismissal_after_the_native_show_deadline() {
        let mut fixture = Fixture::new();
        fixture
            .app
            .world_mut()
            .entity_mut(fixture.status)
            .insert(PresentedAt(Instant::now() - Duration::from_secs(21)));
        fixture.app.update();
        assert!(fixture.requested());
        fixture.acknowledge();
        fixture.app.update();
        assert!(!fixture.requested());
    }

    #[test]
    fn an_idle_boot_owner_wakes_at_its_native_presentation_deadline() {
        let mut fixture = Fixture::new();
        fixture
            .app
            .world_mut()
            .entity_mut(fixture.status)
            .insert(PresentedAt(Instant::now() - Duration::from_secs(19)));
        fixture.app.update();
        assert!(!fixture.requested());
        fixture.wake.recv_timeout(Duration::from_secs(3)).unwrap();
        fixture.app.update();
        assert!(fixture.requested());
        fixture.acknowledge();
        fixture.app.update();
        assert!(!fixture.requested());
    }

    #[test]
    fn replacement_boot_owner_cannot_inherit_an_old_panel_timestamp() {
        let mut fixture = Fixture::new();
        fixture
            .app
            .world_mut()
            .entity_mut(fixture.status)
            .insert(PresentedAt(Instant::now() - Duration::from_secs(21)));
        fixture.app.world_mut().despawn(fixture.status);
        fixture.status = fixture.app.world_mut().spawn(SplashStatus::default()).id();
        fixture
            .app
            .world_mut()
            .get_mut::<Window>(fixture.window)
            .unwrap()
            .visible = true;
        fixture.app.update();
        assert!(!fixture.requested());
    }

    #[test]
    fn fake_clock_triggers_forced_dismissal_at_twenty_seconds_without_sleeping() {
        let clock = Clock::from(1_000);
        let mut fixture = Fixture::new();
        fixture.app.insert_resource(clock.clone());
        fixture
            .app
            .world_mut()
            .entity_mut(fixture.status)
            .insert(PresentedAt(Instant::from(&*clock)));
        fixture.app.update();
        assert!(!fixture.requested());
        let _ = ClockAdvanced::from((&*clock, Duration::from_secs(19)));
        fixture.app.update();
        assert!(!fixture.requested());
        let _ = ClockAdvanced::from((&*clock, Duration::from_secs(1)));
        fixture.app.update();
        assert!(fixture.requested());
        fixture.app.update();
        assert!(
            fixture
                .app
                .world()
                .get::<SplashStatus>(fixture.status)
                .unwrap()
                .reveal_ready
        );
    }
}
