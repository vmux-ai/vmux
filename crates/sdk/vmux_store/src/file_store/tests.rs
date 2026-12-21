use std::path::{Path, PathBuf};
use std::sync::{Arc, mpsc};
use std::task::{Wake, Waker};
use std::time::{Duration, Instant};

use bevy_app::App;
use bevy_ecs::message::Messages;
use vmux_path::AtomicFile;
use vmux_task::TaskWake;

use super::*;
use crate::{State, StorePath};

struct TextCodec;

impl FileStoreCodec for TextCodec {
    type Snapshot = String;

    fn read(path: &Path) -> Result<Self::Snapshot, String> {
        match std::fs::read_to_string(path) {
            Ok(body) => Ok(body),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
            Err(error) => Err(error.to_string()),
        }
    }

    fn write(path: &Path, snapshot: &Self::Snapshot) -> Result<(), String> {
        AtomicFile::write(path, snapshot.as_bytes()).map_err(|error| error.to_string())
    }
}

struct Notify(mpsc::SyncSender<()>);

impl Wake for Notify {
    fn wake(self: Arc<Self>) {
        let _ = self.0.try_send(());
    }

    fn wake_by_ref(self: &Arc<Self>) {
        let _ = self.0.try_send(());
    }
}

fn spawn_owner(app: &mut App, path: PathBuf) -> (Entity, StoreTicket) {
    let entity = app.world_mut().spawn(StorePath::new(path.clone())).id();
    let ticket = {
        let mut clock = app.world_mut().resource_mut::<StoreTicketClock>();
        clock.0 = clock.0.checked_add(1).expect("store generation exhausted");
        StoreTicket {
            owner: entity,
            path,
            generation: clock.0,
        }
    };
    app.world_mut()
        .entity_mut(entity)
        .insert(StoreScope(ticket.clone()));
    (entity, ticket)
}

fn drive_until<T: bevy_ecs::message::Message>(app: &mut App) -> Vec<T> {
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        app.update();
        let items: Vec<T> = app
            .world_mut()
            .resource_mut::<Messages<T>>()
            .drain()
            .collect();
        if !items.is_empty() {
            return items;
        }
        assert!(Instant::now() < deadline, "timed out waiting for store IO");
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn load_and_atomic_save_roundtrip_wakes_task_wake() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("state.txt");
    let (wake_tx, wake_rx) = mpsc::sync_channel(8);

    let mut app = App::new();
    app.add_plugins(FileStorePlugin::<TextCodec>::default())
        .insert_resource(TaskWake(Waker::from(Arc::new(Notify(wake_tx)))));
    let (_, ticket) = spawn_owner(&mut app, path.clone());

    app.world_mut().write_message(FileSaveRequest::<TextCodec> {
        ticket: ticket.clone(),
        revision: 1,
        snapshot: "hello-store".into(),
    });
    let saved = drive_until::<FileSaveResult<TextCodec>>(&mut app);
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0].ticket, ticket);
    assert_eq!(saved[0].revision, 1);
    assert_eq!(saved[0].result, Ok(()));
    assert!(wake_rx.try_recv().is_ok());

    app.world_mut()
        .write_message(FileLoadRequest::<TextCodec>::new(ticket.clone()));
    let loaded = drive_until::<FileLoadResult<TextCodec>>(&mut app);
    assert_eq!(loaded.len(), 1);
    assert_eq!(loaded[0].ticket, ticket);
    assert_eq!(loaded[0].result, Ok("hello-store".to_string()));
}

#[test]
fn duplicate_canonical_path_owner_is_rejected() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("dup.txt");
    let alias = dir.path().join(".").join("dup.txt");

    let mut app = App::new();
    app.add_plugins(FileStorePlugin::<TextCodec>::default());
    let _first = spawn_owner(&mut app, path.clone());
    let (_, second_ticket) = spawn_owner(&mut app, alias);

    app.world_mut()
        .write_message(FileLoadRequest::<TextCodec>::new(second_ticket.clone()));
    let loaded = drive_until::<FileLoadResult<TextCodec>>(&mut app);
    assert_eq!(loaded.len(), 1);
    assert_eq!(loaded[0].ticket, second_ticket);
    assert_eq!(loaded[0].result, Err(FileStoreError::DuplicateOwner));

    app.world_mut().write_message(FileSaveRequest::<TextCodec> {
        ticket: second_ticket.clone(),
        revision: 1,
        snapshot: "blocked".into(),
    });
    let saved = drive_until::<FileSaveResult<TextCodec>>(&mut app);
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0].ticket, second_ticket);
    assert_eq!(saved[0].result, Err(FileStoreError::DuplicateOwner));
    assert!(!path.exists());
}

#[test]
fn retired_owner_ticket_cannot_save_and_state_retry_preserves_dirty_revision() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("retired.txt");
    std::fs::write(&path, "initial").unwrap();

    let mut app = App::new();
    app.add_plugins(FileStorePlugin::<TextCodec>::default());
    let (owner, stale_ticket) = spawn_owner(&mut app, path.clone());
    app.world_mut().entity_mut(owner).remove::<StoreScope>();

    app.world_mut().write_message(FileSaveRequest::<TextCodec> {
        ticket: stale_ticket.clone(),
        revision: 3,
        snapshot: "overwritten".into(),
    });
    let saved = drive_until::<FileSaveResult<TextCodec>>(&mut app);
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0].ticket, stale_ticket);
    assert_eq!(saved[0].result, Err(FileStoreError::StaleTicket));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "initial");

    let mut state = State::default();
    crate::StateMut(&mut state).advance();
    let rev = crate::StateMut(&mut state).begin().unwrap();
    assert!(crate::StateMut(&mut state).retry(rev, FileStoreError::StaleTicket.to_string()));
    assert_eq!(crate::StateOps(&state).dirty(), Some(rev));
}

struct SecondaryCodec;

impl FileStoreCodec for SecondaryCodec {
    type Snapshot = String;

    fn read(path: &Path) -> Result<Self::Snapshot, String> {
        TextCodec::read(path)
    }

    fn write(path: &Path, snapshot: &Self::Snapshot) -> Result<(), String> {
        TextCodec::write(path, snapshot)
    }
}

#[test]
fn two_codecs_on_the_same_path_serialize_within_the_same_frame() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("shared.txt");

    let mut app = App::new();
    app.add_plugins((
        FileStorePlugin::<TextCodec>::default(),
        FileStorePlugin::<SecondaryCodec>::default(),
    ));
    let (_, ticket) = spawn_owner(&mut app, path.clone());

    app.world_mut().write_message(FileSaveRequest::<TextCodec> {
        ticket: ticket.clone(),
        revision: 1,
        snapshot: "first".into(),
    });
    app.world_mut()
        .write_message(FileLoadRequest::<SecondaryCodec>::new(ticket.clone()));

    app.update();
    assert_eq!(
        app.world()
            .resource::<super::types::ActiveStorePaths>()
            .0
            .len(),
        1
    );

    let saved = drive_until::<FileSaveResult<TextCodec>>(&mut app);
    assert_eq!(saved[0].result, Ok(()));
    let loaded = drive_until::<FileLoadResult<SecondaryCodec>>(&mut app);
    assert_eq!(loaded[0].result, Ok("first".to_string()));
    assert!(
        app.world()
            .resource::<super::types::ActiveStorePaths>()
            .0
            .is_empty()
    );
}
