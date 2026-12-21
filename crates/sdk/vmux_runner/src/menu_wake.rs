use bevy_app::{App, Plugin, PreUpdate};
use bevy_ecs::prelude::{Commands, Res};
use vmux_ecs::JobWake;
use vmux_menu::MenuWake;

pub struct MenuWakePlugin;

impl Plugin for MenuWakePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(PreUpdate, sync);
    }
}

fn sync(job_wake: Option<Res<JobWake>>, menu_wake: Option<Res<MenuWake>>, mut commands: Commands) {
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

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::task::{Wake, Waker};

    use super::*;

    struct CountWake(AtomicUsize);

    impl Wake for CountWake {
        fn wake(self: Arc<Self>) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }

    #[test]
    fn mirrors_job_wake_into_menu_wake_and_updates_when_replaced() {
        let mut app = App::new();
        app.add_plugins(MenuWakePlugin);
        app.update();
        assert!(app.world().get_resource::<MenuWake>().is_none());

        let first = Arc::new(CountWake(AtomicUsize::new(0)));
        app.insert_resource(JobWake(Waker::from(Arc::clone(&first))));
        app.update();
        app.world().resource::<MenuWake>().0.wake_by_ref();
        assert_eq!(first.0.load(Ordering::SeqCst), 1);

        let second = Arc::new(CountWake(AtomicUsize::new(0)));
        app.insert_resource(JobWake(Waker::from(Arc::clone(&second))));
        app.update();
        app.world().resource::<MenuWake>().0.wake_by_ref();
        assert_eq!(first.0.load(Ordering::SeqCst), 1);
        assert_eq!(second.0.load(Ordering::SeqCst), 1);
    }
}
