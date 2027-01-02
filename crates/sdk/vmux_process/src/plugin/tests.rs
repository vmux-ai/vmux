use std::env;
use std::fs;
use std::future::Future;
pub use std::io::{self, Write};
pub use std::path::{Path, PathBuf};
pub use std::sync::{Arc, Mutex};
use std::thread;
pub use std::time::{Duration, Instant};

use tokio::runtime::{Builder as TokioBuilder, Runtime as AsyncRuntime};
pub use tokio::sync::{broadcast, mpsc};
use tokio::task;
pub use vmux_api::protocol::CopyModeKey;

pub(super) use super::*;
use crate::platform::PtyReaderDrained;
pub(super) use crate::viewport::ViewportPace;
pub(super) use crate::{
    EnterCopyMode, FeedOutput, Launch, OutputText, RemoveProcess, ResizeProcess, Runtime,
    RuntimeBundle, RuntimeCall, Snapshot, TranscriptText,
};

mod lifecycle;
mod viewport;

#[derive(Component)]
struct RetainedInput {
    _original: ProcessInput,
}

#[derive(Clone)]
struct CapturingWriter(Arc<Mutex<Vec<u8>>>);

impl Write for CapturingWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

struct ProcessFixture {
    app: App,
    runtime: Runtime,
    rt: AsyncRuntime,
    wake_rx: mpsc::UnboundedReceiver<()>,
}

impl ProcessFixture {
    fn new() -> Self {
        let rt = TokioBuilder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio test runtime");
        let (wake, wake_rx) = mpsc::unbounded_channel();
        let inboxes = RuntimeBundle::from(wake);
        let runtime = inboxes.handle.0.clone();
        let mut app = App::new();
        app.add_plugins((
            (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
            ProcessPlugin,
        ));
        app.world_mut()
            .spawn((Name::new("vmux process runtime"), inboxes));
        Self {
            app,
            runtime,
            rt,
            wake_rx,
        }
    }

    fn with_reader_delay(delay: Duration) -> Self {
        let mut fixture = Self::new();
        fixture.app.insert_resource(ReaderSendDelay(delay));
        fixture
    }

    fn run<T: Send + 'static>(&mut self, future: impl Future<Output = T> + Send + 'static) -> T {
        let handle = self.rt.spawn(future);
        let deadline = Instant::now() + Duration::from_secs(5);
        while !handle.is_finished() {
            assert!(
                Instant::now() < deadline,
                "process runtime request timed out"
            );
            self.rt.block_on(task::yield_now());
            self.app.update();
        }
        self.rt.block_on(handle).unwrap()
    }

    fn spawn(&mut self, launch: Launch) -> Result<Created, ProcessRuntimeError> {
        let runtime = self.runtime.clone();
        self.run(async move { RuntimeCall::from((&runtime, launch)).await })
    }

    fn spawn_capturing(
        &mut self,
        cols: u16,
        rows: u16,
    ) -> (
        ProcessId,
        broadcast::Receiver<ProcessUpdate>,
        Arc<Mutex<Vec<u8>>>,
    ) {
        let id = ProcessId::default();
        let created = self
            .spawn(Launch {
                id,
                command: "/bin/sh".into(),
                args: vec!["-c".into(), "sleep 60".into()],
                cwd: String::new(),
                env: Vec::new(),
                cols,
                rows,
                keep_after_exit: false,
                history_limit: None,
            })
            .expect("process should spawn");
        let captured = Arc::new(Mutex::new(Vec::new()));
        let entity = self.entity(id).expect("process entity");
        let mut entity_mut = self.app.world_mut().entity_mut(entity);
        let original = entity_mut.take::<ProcessInput>();
        entity_mut.insert(ProcessInput(PtyInputWriter::from(
            Box::new(CapturingWriter(Arc::clone(&captured))) as Box<dyn Write + Send>,
        )));
        if let Some(original) = original {
            entity_mut.insert(RetainedInput {
                _original: original,
            });
        }
        (id, created.updates, captured)
    }

    fn entity(&mut self, id: ProcessId) -> Option<Entity> {
        let mut query = self.app.world_mut().query::<(Entity, &ProcessId)>();
        query
            .iter(self.app.world())
            .find(|(_, process_id)| **process_id == id)
            .map(|(entity, _)| entity)
    }

    fn drain_output(&mut self, duration: Duration) {
        let deadline = Instant::now() + duration;
        while Instant::now() < deadline {
            self.app.update();
            thread::sleep(Duration::from_millis(10));
        }
    }

    fn wait_for_snapshot_text(&mut self, id: ProcessId, needle: &str) -> String {
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            self.app.update();
            let runtime = self.runtime.clone();
            let snapshot = self
                .run(async move { RuntimeCall::<Snapshot>::from((&runtime, id)).await })
                .expect("snapshot");
            let text = Self::snapshot_text(snapshot);
            if text.contains(needle) || Instant::now() >= deadline {
                return text;
            }
            thread::sleep(Duration::from_millis(10));
        }
    }

    fn snapshot_text(snapshot: Snapshot) -> String {
        snapshot
            .lines
            .iter()
            .map(|line| {
                line.spans
                    .iter()
                    .map(|span| span.text.as_str())
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn shutdown(&mut self) {
        self.app
            .world_mut()
            .run_schedule(vmux_ecs::ShutdownComplete);
        self.app.update();
    }
}

impl Drop for ProcessFixture {
    fn drop(&mut self) {
        self.shutdown();
    }
}

struct DirectoryFixture {
    fixture: ProcessFixture,
    id: ProcessId,
    root: PathBuf,
    target: PathBuf,
}

impl DirectoryFixture {
    fn start() -> Self {
        let root = env::temp_dir().join(format!("vmux-directory-pty-{}", ProcessId::default()));
        let target = root.join("space ' $name `false` % # ?");
        fs::create_dir_all(&target).unwrap();
        let root = root.canonicalize().unwrap();
        let target = target.canonicalize().unwrap();
        let mut fixture = ProcessFixture::new();
        let id = ProcessId::default();
        fixture
            .spawn(Launch {
                id,
                command: "/bin/bash".into(),
                args: vec!["--noprofile".into(), "-i".into()],
                cwd: root.to_string_lossy().into_owned(),
                env: vec![("PATH".into(), "/usr/bin:/bin".into())],
                cols: 160,
                rows: 24,
                keep_after_exit: false,
                history_limit: None,
            })
            .unwrap();
        Self {
            fixture,
            id,
            root,
            target,
        }
    }

    fn ready(&mut self, target: &Path) {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            self.fixture.app.update();
            let entity = self.fixture.entity(self.id).unwrap();
            let cwd = self
                .fixture
                .app
                .world()
                .get::<ProcessDirectory>(entity)
                .unwrap()
                .0
                .clone();
            let ready = bool::from(
                &self
                    .fixture
                    .app
                    .world()
                    .get::<ProcessInput>(entity)
                    .unwrap()
                    .0,
            );
            let drained = {
                let mut process_pty = self
                    .fixture
                    .app
                    .world_mut()
                    .get_mut::<ProcessPty>(entity)
                    .unwrap();
                let pty = process_pty.0.get();
                PtyReaderDrained::from((pty.master.as_deref(), &pty.reader_state)).0
            };
            if Path::new(&cwd) == target && ready && drained {
                return;
            }
            if Instant::now() >= deadline {
                let runtime = self.fixture.runtime.clone();
                let id = self.id;
                let text = self
                    .fixture
                    .run(async move { RuntimeCall::from((&runtime, TranscriptText(id))).await })
                    .unwrap();
                panic!("shell directory or prompt did not settle: {text}");
            }
            thread::sleep(Duration::from_millis(5));
        }
    }
}

impl Drop for DirectoryFixture {
    fn drop(&mut self) {
        self.fixture.shutdown();
        let _ = fs::remove_dir_all(&self.root);
    }
}
