use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use bevy_app::Update;

use super::*;

struct CountWake(AtomicUsize);

impl CountWake {
    fn new() -> Arc<Self> {
        Arc::new(Self(AtomicUsize::new(0)))
    }

    fn count(&self) -> usize {
        self.0.load(Ordering::Acquire)
    }
}

impl std::task::Wake for CountWake {
    fn wake(self: Arc<Self>) {
        self.0.fetch_add(1, Ordering::AcqRel);
    }

    fn wake_by_ref(self: &Arc<Self>) {
        self.0.fetch_add(1, Ordering::AcqRel);
    }
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
struct TestMessage(u32);

#[derive(Resource, Default)]
struct ReceivedMessages(Vec<u32>);

fn record_messages(mut reader: MessageReader<TestMessage>, mut received: ResMut<ReceivedMessages>) {
    for message in reader.read() {
        received.0.push(message.0);
    }
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
struct SpawnedItem(u32);

#[derive(Resource, Default)]
struct DeliveredItems(Vec<(Entity, u32)>);

#[derive(Component)]
struct DespawnOnItem(u32);

fn record_entity_item(
    mut trigger: On<ChannelReceived<u32>>,
    despawn_on: Query<&DespawnOnItem>,
    replace_on: Query<&ReplaceOnItem>,
    mut delivered: ResMut<DeliveredItems>,
    mut commands: Commands,
) {
    let entity = trigger.event().entity;
    let Some(value) = ChannelReceivedMut(trigger.event_mut()).take() else {
        return;
    };
    delivered.0.push((entity, value));
    if despawn_on.get(entity).is_ok_and(|rule| rule.0 == value) {
        commands.entity(entity).despawn();
    }
    if let Ok(rule) = replace_on.get(entity)
        && rule.trigger == value
        && let Some(next) = rule.replacement.lock().unwrap().take()
    {
        commands.entity(entity).insert(next);
    }
}

#[test]
fn message_channel_drains_in_fifo_order_and_wakes_on_send() {
    let mut app = App::new();
    let wake = CountWake::new();
    let (raw_sender, raw_receiver) = Channel::open(None, Some(Waker::from(Arc::clone(&wake))));
    let sender = MessageSender::<TestMessage> { sender: raw_sender };
    let channel = MessageChannel::<TestMessage> {
        receiver: raw_receiver,
    };
    app.insert_resource(sender.clone())
        .insert_resource(channel)
        .init_resource::<ReceivedMessages>()
        .add_plugins(AsyncChannelPlugin::message::<TestMessage>())
        .add_systems(Update, record_messages);

    MessageSenderOps(&sender).send(TestMessage(10)).unwrap();
    MessageSenderOps(&sender).send(TestMessage(20)).unwrap();
    MessageSenderOps(&sender).send(TestMessage(30)).unwrap();
    assert_eq!(wake.count(), 3);

    app.update();
    assert_eq!(app.world().resource::<ReceivedMessages>().0, [10, 20, 30]);

    app.update();
    assert_eq!(app.world().resource::<ReceivedMessages>().0, [10, 20, 30]);
}

#[test]
fn bounded_message_channel_enforces_capacity_and_preserves_order_after_drain() {
    let mut app = App::new();
    app.init_resource::<ReceivedMessages>()
        .add_plugins(AsyncChannelPlugin::message::<TestMessage>().bounded(2))
        .add_systems(Update, record_messages);

    let sender = app.world().resource::<MessageSender<TestMessage>>().clone();
    MessageSenderOps(&sender).send(TestMessage(1)).unwrap();
    MessageSenderOps(&sender).send(TestMessage(2)).unwrap();
    let error = MessageSenderOps(&sender).send(TestMessage(3)).unwrap_err();
    assert_eq!(error.kind(), ChannelSendErrorKind::Full);
    assert_eq!(error.into_inner(), TestMessage(3));

    app.update();
    assert_eq!(app.world().resource::<ReceivedMessages>().0, [1, 2]);

    MessageSenderOps(&sender).send(TestMessage(3)).unwrap();
    app.update();
    assert_eq!(app.world().resource::<ReceivedMessages>().0, [1, 2, 3]);
}

#[test]
fn message_sender_auto_binds_channel_wake_and_wakes_for_queued_items() {
    let mut app = App::new();
    app.init_resource::<ReceivedMessages>()
        .add_plugins(AsyncChannelPlugin::message::<TestMessage>())
        .add_systems(Update, record_messages);

    let sender = app.world().resource::<MessageSender<TestMessage>>().clone();
    let wake = CountWake::new();
    app.insert_resource(ChannelWake(Waker::from(Arc::clone(&wake))));

    MessageSenderOps(&sender).send(TestMessage(1)).unwrap();
    assert_eq!(wake.count(), 0);

    app.update();
    assert_eq!(wake.count(), 1);
    assert_eq!(app.world().resource::<ReceivedMessages>().0, [1]);

    MessageSenderOps(&sender).send(TestMessage(2)).unwrap();
    assert_eq!(wake.count(), 2);
    app.update();
    assert_eq!(app.world().resource::<ReceivedMessages>().0, [1, 2]);
}

#[test]
fn spawn_channel_spawns_resource_and_component_bundles_before_update() {
    let mut app = App::new();
    let wake = CountWake::new();
    app.add_plugins(AsyncChannelPlugin::spawn::<SpawnedItem>().bounded(2));

    let resource_sender = app.world().resource::<SpawnSender<SpawnedItem>>().clone();
    SpawnSenderOps(&resource_sender).bind_waker(Waker::from(Arc::clone(&wake)));
    let (component_sender, component_channel) =
        SpawnReceiverOps::<SpawnedItem>::unbounded_with_waker(Waker::from(Arc::clone(&wake)));
    let owner = app.world_mut().spawn(component_channel).id();

    SpawnSenderOps(&resource_sender)
        .send(SpawnedItem(1))
        .unwrap();
    SpawnSenderOps(&resource_sender)
        .send(SpawnedItem(2))
        .unwrap();
    assert_eq!(
        SpawnSenderOps(&resource_sender)
            .send(SpawnedItem(99))
            .unwrap_err()
            .kind(),
        ChannelSendErrorKind::Full
    );
    SpawnSenderOps(&component_sender)
        .send(SpawnedItem(3))
        .unwrap();
    assert_eq!(wake.count(), 3);

    app.update();
    let mut values = app
        .world_mut()
        .query::<&SpawnedItem>()
        .iter(app.world())
        .map(|item| item.0)
        .collect::<Vec<_>>();
    values.sort();
    assert_eq!(values, [1, 2, 3]);

    app.world_mut().entity_mut(owner).despawn();
    assert!(SpawnSenderOps(&component_sender).is_closed());
    assert_eq!(
        SpawnSenderOps(&component_sender)
            .send(SpawnedItem(4))
            .unwrap_err()
            .kind(),
        ChannelSendErrorKind::Closed
    );
}

#[test]
fn entity_channel_delivers_per_entity_and_marks_disconnect_after_draining() {
    let mut app = App::new();
    app.init_resource::<DeliveredItems>()
        .add_plugins(AsyncChannelPlugin::<u32>::default())
        .add_observer(record_entity_item);

    let wake = CountWake::new();
    let (first_tx, first_rx) =
        AsyncChannelOps::<u32>::unbounded_with_waker(Waker::from(Arc::clone(&wake)));
    let (second_tx, second_rx) = AsyncChannelOps::<u32>::unbounded();
    let first = app.world_mut().spawn(first_rx).id();
    let second = app.world_mut().spawn(second_rx).id();

    first_tx.send(1).unwrap();
    first_tx.send(2).unwrap();
    second_tx.send(10).unwrap();
    drop(first_tx);
    assert_eq!(wake.count(), 3);

    app.update();

    let delivered = &app.world().resource::<DeliveredItems>().0;
    let first_items = delivered
        .iter()
        .filter_map(|(entity, value)| (*entity == first).then_some(*value))
        .collect::<Vec<_>>();
    let second_items = delivered
        .iter()
        .filter_map(|(entity, value)| (*entity == second).then_some(*value))
        .collect::<Vec<_>>();
    assert_eq!(first_items, [1, 2]);
    assert_eq!(second_items, [10]);
    assert!(app.world().get::<ChannelClosed<u32>>(first).is_some());
    assert!(app.world().get::<ChannelClosed<u32>>(second).is_none());

    let (replacement_tx, replacement_rx) = AsyncChannelOps::<u32>::unbounded();
    app.world_mut().entity_mut(first).insert(replacement_rx);
    app.update();
    assert!(app.world().get::<ChannelClosed<u32>>(first).is_none());
    replacement_tx.send(3).unwrap();
    app.update();
    assert!(
        app.world()
            .resource::<DeliveredItems>()
            .0
            .contains(&(first, 3))
    );
}

#[test]
fn despawning_entity_closes_channel_and_skips_remaining_queued_items() {
    let mut app = App::new();
    app.init_resource::<DeliveredItems>()
        .add_plugins(AsyncChannelPlugin::<u32>::default())
        .add_observer(record_entity_item);

    let (tx, rx) = AsyncChannelOps::<u32>::unbounded();
    let entity = app.world_mut().spawn((rx, DespawnOnItem(1))).id();

    tx.send(1).unwrap();
    tx.send(2).unwrap();
    app.update();

    assert_eq!(app.world().resource::<DeliveredItems>().0, [(entity, 1)]);
    assert!(app.world().get_entity(entity).is_err());
    assert!(tx.is_closed());
    assert_eq!(tx.send(3).unwrap_err().kind(), ChannelSendErrorKind::Closed);
}

#[test]
fn closing_channel_with_self_referential_sender_payload_does_not_deadlock() {
    let (self_tx, self_rx) = AsyncChannelOps::<SelfPayload>::unbounded();
    self_tx
        .send(SelfPayload {
            _sender: Some(self_tx.clone()),
        })
        .unwrap();
    AsyncChannelOps(&self_rx).close_and_clear();
    assert_eq!(
        self_tx
            .send(SelfPayload { _sender: None })
            .unwrap_err()
            .kind(),
        ChannelSendErrorKind::Closed
    );
}

struct SelfPayload {
    _sender: Option<ChannelSender<SelfPayload>>,
}

#[derive(Component)]
struct ReplaceOnItem {
    trigger: u32,
    replacement: Mutex<Option<AsyncChannel<u32>>>,
}

#[test]
fn replacing_entity_channel_during_final_delivery_does_not_mark_replacement_closed() {
    let mut app = App::new();
    app.init_resource::<DeliveredItems>()
        .add_plugins(AsyncChannelPlugin::<u32>::default())
        .add_observer(record_entity_item);

    let (old_tx, old_rx) = AsyncChannelOps::<u32>::unbounded();
    let (new_tx, new_rx) = AsyncChannelOps::<u32>::unbounded();
    let entity = app
        .world_mut()
        .spawn((
            old_rx,
            ReplaceOnItem {
                trigger: 1,
                replacement: Mutex::new(Some(new_rx)),
            },
        ))
        .id();

    old_tx.send(1).unwrap();
    old_tx.send(2).unwrap();
    drop(old_tx);

    app.update();

    assert_eq!(app.world().resource::<DeliveredItems>().0, [(entity, 1)]);
    assert!(app.world().get::<ChannelClosed<u32>>(entity).is_none());
    new_tx.send(3).unwrap();
    app.update();
    assert_eq!(
        app.world().resource::<DeliveredItems>().0,
        [(entity, 1), (entity, 3)]
    );
    assert!(app.world().get::<ChannelClosed<u32>>(entity).is_none());
}

#[crate::channels]
struct GroupedSenders {
    #[channel(default)]
    counter: AtomicUsize,
    spawns: SpawnSender<SpawnedItem>,
    stream: ChannelSender<u32>,
    #[channel(manual)]
    manual: ChannelSender<String>,
}

#[test]
fn channels_attribute_opens_registers_and_respects_manual_opt_out() {
    let mut app = App::new();
    app.init_resource::<DeliveredItems>()
        .add_observer(record_entity_item);
    GroupedSenders::add_channels(&mut app);

    let wake = CountWake::new();
    let (senders, receivers) = GroupedSenders::open_with_waker(Waker::from(Arc::clone(&wake)));
    let entity = app.world_mut().spawn(receivers).id();

    assert_eq!(senders.counter.load(Ordering::Acquire), 0);
    SpawnSenderOps(&senders.spawns)
        .send(SpawnedItem(7))
        .unwrap();
    senders.stream.send(99).unwrap();
    senders.manual.send("held".into()).unwrap();
    assert_eq!(wake.count(), 3);

    app.update();

    let spawned = app
        .world_mut()
        .query::<&SpawnedItem>()
        .iter(app.world())
        .map(|item| item.0)
        .collect::<Vec<_>>();
    assert_eq!(spawned, [7]);
    assert_eq!(app.world().resource::<DeliveredItems>().0, [(entity, 99)]);
    assert_eq!(
        AsyncChannelOps(app.world().get::<AsyncChannel<String>>(entity).unwrap())
            .try_recv()
            .as_deref(),
        Some("held")
    );
}

#[derive(Resource, Default)]
struct OrderedLog(Vec<&'static str>);

struct FirstEvent;

struct SecondEvent;

fn record_first(_: On<ChannelReceived<FirstEvent>>, mut log: ResMut<OrderedLog>) {
    log.0.push("first");
}

fn record_second(_: On<ChannelReceived<SecondEvent>>, mut log: ResMut<OrderedLog>) {
    log.0.push("second");
}

#[test]
fn channel_drain_sets_enforce_explicit_cross_channel_ordering() {
    let mut app = App::new();
    app.init_resource::<OrderedLog>()
        .add_plugins((
            AsyncChannelPlugin::<SecondEvent>::default(),
            AsyncChannelPlugin::<FirstEvent>::default(),
        ))
        .configure_sets(
            PreUpdate,
            (
                ChannelDrain::of::<FirstEvent>(),
                ChannelDrain::of::<SecondEvent>(),
            )
                .chain(),
        )
        .add_observer(record_second)
        .add_observer(record_first);

    let (first_tx, first_rx) = AsyncChannelOps::<FirstEvent>::unbounded();
    let (second_tx, second_rx) = AsyncChannelOps::<SecondEvent>::unbounded();
    app.world_mut().spawn((first_rx, second_rx));

    second_tx.send(SecondEvent).unwrap();
    first_tx.send(FirstEvent).unwrap();
    app.update();

    assert_eq!(app.world().resource::<OrderedLog>().0, ["first", "second"]);
}
