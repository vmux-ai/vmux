use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::task::{Wake, Waker};

use bevy_app::App;
use bevy_ecs::prelude::*;
use vmux_ecs::channel::{AsyncChannel, ChannelReceived, ChannelSender, SpawnSender};

struct CountWake(AtomicUsize);

impl CountWake {
    fn new() -> Arc<Self> {
        Arc::new(Self(AtomicUsize::new(0)))
    }

    fn count(&self) -> usize {
        self.0.load(Ordering::Acquire)
    }
}

impl Wake for CountWake {
    fn wake(self: Arc<Self>) {
        self.0.fetch_add(1, Ordering::AcqRel);
    }

    fn wake_by_ref(self: &Arc<Self>) {
        self.0.fetch_add(1, Ordering::AcqRel);
    }
}

#[derive(Component)]
struct SpawnedItem(u32);

#[derive(Resource, Default)]
struct DeliveredItems(Vec<(Entity, u32)>);

fn record_entity_item(
    mut received: On<ChannelReceived<u32>>,
    mut delivered: ResMut<DeliveredItems>,
) {
    if let Some(item) = received.item.take() {
        delivered.0.push((received.entity, item));
    }
}

#[vmux_ecs::channels]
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
    senders.spawns.send(SpawnedItem(7)).unwrap();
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
        app.world()
            .get::<AsyncChannel<String>>(entity)
            .unwrap()
            .try_recv()
            .as_deref(),
        Some("held")
    );
}
