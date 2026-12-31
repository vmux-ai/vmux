use std::marker::PhantomData;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::{Message, MessageWriter, PopulatedMessageReader, Resource};

pub struct MessageMapPlugin<In, Out> {
    pub map: fn(&In) -> Option<Out>,
}

#[derive(Resource)]
struct RegisteredMessageMap<In, Out>(PhantomData<fn() -> (In, Out)>);

impl<In, Out> Plugin for MessageMapPlugin<In, Out>
where
    In: Message,
    Out: Message,
{
    fn build(&self, app: &mut App) {
        let map = self.map;
        app.add_message::<In>().add_message::<Out>();
        if !app
            .world()
            .contains_resource::<RegisteredMessageMap<In, Out>>()
        {
            app.insert_resource(RegisteredMessageMap::<In, Out>(PhantomData))
                .add_systems(
                    Update,
                    move |mut reader: PopulatedMessageReader<In>,
                          mut writer: MessageWriter<Out>| {
                        for message in reader.read() {
                            if let Some(mapped) = map(message) {
                                writer.write(mapped);
                            }
                        }
                    },
                );
        }
    }

    fn is_unique(&self) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy_ecs::message::Messages;

    #[derive(Message, Clone, Copy)]
    struct Source(u32);

    #[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
    struct Mapped(u32);

    #[test]
    fn maps_matching_messages_and_ignores_filtered_ones() {
        let mut app = App::new();
        app.add_plugins((
            MessageMapPlugin::<Source, Mapped> {
                map: |source| (source.0 > 0).then_some(Mapped(source.0 * 2)),
            },
            MessageMapPlugin::<Source, Mapped> {
                map: |source| (source.0 > 0).then_some(Mapped(source.0 * 2)),
            },
        ));
        app.world_mut().write_message(Source(0));
        app.world_mut().write_message(Source(3));
        app.update();

        let emitted: Vec<Mapped> = app
            .world_mut()
            .resource_mut::<Messages<Mapped>>()
            .drain()
            .collect();
        assert_eq!(emitted, vec![Mapped(6)]);
    }
}
