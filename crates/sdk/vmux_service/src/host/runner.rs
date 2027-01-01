use tokio::runtime::Handle;
use tokio::sync::mpsc;
use vmux_ecs::{AppRunner, HeadlessTokioRunner};

pub struct WakeDrivenRunner {
    inner: HeadlessTokioRunner,
}

impl From<(Handle, mpsc::UnboundedReceiver<()>, mpsc::Receiver<()>)> for WakeDrivenRunner {
    fn from(
        (runtime, wake_rx, signal_rx): (Handle, mpsc::UnboundedReceiver<()>, mpsc::Receiver<()>),
    ) -> Self {
        Self {
            inner: HeadlessTokioRunner::new(runtime)
                .with_wake_channel(wake_rx)
                .with_shutdown_channel(signal_rx),
        }
    }
}

impl From<WakeDrivenRunner> for AppRunner {
    fn from(runner: WakeDrivenRunner) -> Self {
        Self::from(runner.inner)
    }
}

#[cfg(test)]
mod tests {
    use std::marker::PhantomData;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, OnceLock};
    use std::time::Duration;

    use bevy_app::prelude::*;
    use bevy_ecs::prelude::{MessageWriter, Query, Res, ResMut};
    use tokio::runtime::{Builder, Runtime};
    use tokio::sync::oneshot;
    use vmux_ecs::ParkOutcome;
    use vmux_manifest::manifest::{
        FeatureDeclaration, FeatureManifest, ManifestPlugin, RegisteredManifest, Registry,
    };
    use vmux_process::{RuntimeBundle, RuntimeCall};

    use super::*;

    #[derive(bevy_ecs::prelude::Resource)]
    struct BeginDrain(Option<oneshot::Sender<()>>);

    impl BeginDrain {
        fn begin(mut state: ResMut<Self>) {
            state.0.take().unwrap().send(()).unwrap();
        }
    }

    #[test]
    fn shutdown_keeps_processing_ecs_requests_until_the_closing_task_finishes() {
        let rt = WakeDrivenRunner::test_runtime();
        let (wake_tx, wake_rx) = mpsc::unbounded_channel();
        let (signal_tx, signal_rx) = mpsc::channel(1);
        signal_tx.try_send(()).unwrap();
        let inboxes = RuntimeBundle::from(wake_tx);
        let processes = inboxes.handle.0.clone();
        let finalized = Arc::new(AtomicBool::new(false));
        let done = finalized.clone();
        let (begin, started) = oneshot::channel();
        let task = rt.spawn(async move {
            started.await.unwrap();
            assert!(
                RuntimeCall::<Vec<vmux_api::protocol::ProcessInfo>>::from(&processes)
                    .await
                    .unwrap()
                    .is_empty()
            );
            done.store(true, Ordering::SeqCst);
        });
        let mut app = App::new();
        app.add_plugins(vmux_process::ProcessPlugin)
            .insert_resource(BeginDrain(Some(begin)))
            .add_systems(vmux_ecs::Shutdown, BeginDrain::begin)
            .set_runner(AppRunner::from(WakeDrivenRunner::from((
                rt.handle().clone(),
                wake_rx,
                signal_rx,
            ))));
        app.world_mut().spawn(inboxes);
        app.world_mut().spawn((
            vmux_ecs::AsyncTaskHandle::from(task),
            vmux_ecs::ShutdownPending,
        ));
        assert_eq!(app.run(), AppExit::Success);
        assert!(finalized.load(Ordering::SeqCst));
    }

    #[derive(bevy_ecs::prelude::Resource)]
    struct Finalized(Arc<AtomicBool>);

    impl Finalized {
        fn finish(state: Res<Self>) {
            state.0.store(true, Ordering::SeqCst);
        }
    }

    #[test]
    fn shutdown_signal_runs_registered_cleanup_before_dropping_the_application() {
        let rt = WakeDrivenRunner::test_runtime();
        let (_wake_tx, wake_rx) = mpsc::unbounded_channel();
        let (signal_tx, signal_rx) = mpsc::channel(1);
        signal_tx.try_send(()).unwrap();
        let finalized = Arc::new(AtomicBool::new(false));
        let mut app = App::new();
        app.insert_resource(Finalized(finalized.clone()))
            .add_systems(vmux_ecs::Shutdown, Finalized::finish)
            .set_runner(AppRunner::from(WakeDrivenRunner::from((
                rt.handle().clone(),
                wake_rx,
                signal_rx,
            ))));
        assert_eq!(app.run(), AppExit::Success);
        assert!(finalized.load(Ordering::SeqCst));
    }

    struct Feature;

    impl Feature {
        const MANIFEST: FeatureDeclaration<Self> = FeatureDeclaration {
            source: "(commands: [(id: \"runner.check\", label: \"Check\", group: \"File\")])",
            cache: || {
                static CACHE: OnceLock<FeatureManifest> = OnceLock::new();
                &CACHE
            },
            cli_commands: &[],
            marker: PhantomData,
        };
    }

    #[derive(bevy_ecs::prelude::Resource)]
    struct Frozen(Arc<AtomicBool>);

    impl Frozen {
        fn check(
            registries: Query<&Registry>,
            frozen: Res<Self>,
            mut exits: MessageWriter<AppExit>,
        ) {
            assert!(registries.iter().next().is_some_and(|registry| {
                RegisteredManifest::from((Feature::MANIFEST, registry))
                    .0
                    .is_some()
            }));
            frozen.0.store(true, Ordering::SeqCst);
            exits.write(AppExit::Success);
        }
    }

    #[test]
    fn feature_registry_is_frozen_before_the_first_runner_update() {
        let rt = WakeDrivenRunner::test_runtime();
        let (_wake_tx, wake_rx) = mpsc::unbounded_channel();
        let (_signal_tx, signal_rx) = mpsc::channel(1);
        let frozen = Arc::new(AtomicBool::new(false));
        let mut app = App::new();
        app.add_plugins((
            vmux_manifest::RegistryPlugin,
            ManifestPlugin::new(Feature::MANIFEST),
        ))
        .insert_resource(Frozen(frozen.clone()))
        .add_systems(Update, Frozen::check)
        .set_runner(AppRunner::from(WakeDrivenRunner::from((
            rt.handle().clone(),
            wake_rx,
            signal_rx,
        ))));
        assert_eq!(app.run(), AppExit::Success);
        assert!(frozen.load(Ordering::SeqCst));
    }

    impl WakeDrivenRunner {
        fn test_runtime() -> Runtime {
            Builder::new_multi_thread()
                .worker_threads(1)
                .enable_all()
                .build()
                .unwrap()
        }
    }

    #[test]
    fn a_burst_of_wakes_costs_one_update() {
        let rt = WakeDrivenRunner::test_runtime();
        let (wake_tx, wake_rx) = mpsc::unbounded_channel();
        let (_signal_tx, signal_rx) = mpsc::channel(1);
        for _ in 0..5 {
            wake_tx.send(()).unwrap();
        }

        let mut runner = WakeDrivenRunner::from((rt.handle().clone(), wake_rx, signal_rx));
        let outcome = runner.inner.park(Duration::from_secs(30));

        assert_eq!(outcome, ParkOutcome::Woken);
        assert!(
            !runner.inner.try_recv_wake(),
            "the other four wakes should have been coalesced into this update"
        );
    }

    #[test]
    fn an_idle_daemon_wakes_only_on_the_housekeeping_floor() {
        let rt = WakeDrivenRunner::test_runtime();
        let (_wake_tx, wake_rx) = mpsc::unbounded_channel();
        let (_signal_tx, signal_rx) = mpsc::channel(1);

        let mut runner = WakeDrivenRunner::from((rt.handle().clone(), wake_rx, signal_rx));
        let outcome = runner.inner.park(Duration::from_millis(10));

        assert_eq!(outcome, ParkOutcome::TimedOut);
    }

    #[test]
    fn a_signal_stops_the_runner() {
        let rt = WakeDrivenRunner::test_runtime();
        let (_wake_tx, wake_rx) = mpsc::unbounded_channel();
        let (signal_tx, signal_rx) = mpsc::channel(1);
        signal_tx.try_send(()).unwrap();

        let mut runner = WakeDrivenRunner::from((rt.handle().clone(), wake_rx, signal_rx));
        let outcome = runner.inner.park(Duration::from_secs(30));

        assert_eq!(outcome, ParkOutcome::Shutdown);
    }

    #[test]
    fn the_server_dropping_its_wake_sender_stops_the_runner() {
        let rt = WakeDrivenRunner::test_runtime();
        let (wake_tx, wake_rx) = mpsc::unbounded_channel::<()>();
        let (_signal_tx, signal_rx) = mpsc::channel(1);
        drop(wake_tx);

        let mut runner = WakeDrivenRunner::from((rt.handle().clone(), wake_rx, signal_rx));
        let outcome = runner.inner.park(Duration::from_secs(30));

        assert_eq!(outcome, ParkOutcome::Shutdown);
    }

    #[test]
    fn the_app_exits_when_a_signal_arrives() {
        let rt = WakeDrivenRunner::test_runtime();
        let (wake_tx, wake_rx) = mpsc::unbounded_channel();
        let (signal_tx, signal_rx) = mpsc::channel(1);
        signal_tx.try_send(()).unwrap();

        let mut app = App::new();
        app.set_runner(AppRunner::from(WakeDrivenRunner::from((
            rt.handle().clone(),
            wake_rx,
            signal_rx,
        ))));

        assert_eq!(app.run(), AppExit::Success);
        drop(wake_tx);
    }
}
