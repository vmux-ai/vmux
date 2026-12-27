use std::marker::PhantomData;

use bevy_app::{App, Last, Plugin};
use bevy_ecs::message::{Message, MessageReader};
use bevy_ecs::prelude::{ResMut, Resource};

#[derive(Resource, Debug, PartialEq, Eq)]
pub struct MessageRecorder<M: Message>(pub Vec<M>);

impl<M: Message> Default for MessageRecorder<M> {
    fn default() -> Self {
        Self(Vec::new())
    }
}

#[vmux_ecs::phantom_default]
pub struct MessageRecorderPlugin<M: Message + Clone>(PhantomData<fn() -> M>);

#[derive(Resource)]
struct MessageRecorderRegistered<M: Message>(PhantomData<fn() -> M>);

impl<M: Message + Clone> Plugin for MessageRecorderPlugin<M> {
    fn build(&self, app: &mut App) {
        if app
            .world()
            .contains_resource::<MessageRecorderRegistered<M>>()
        {
            return;
        }
        app.insert_resource(MessageRecorderRegistered::<M>(PhantomData))
            .add_message::<M>()
            .init_resource::<MessageRecorder<M>>()
            .add_systems(Last, record_messages::<M>);
    }

    fn is_unique(&self) -> bool {
        false
    }
}

fn record_messages<M: Message + Clone>(
    mut reader: MessageReader<M>,
    mut recorder: ResMut<MessageRecorder<M>>,
) {
    for message in reader.read() {
        recorder.0.push(message.clone());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::TestApp;

    #[derive(Message, Clone, Debug, PartialEq, Eq)]
    struct SampleMessage(u32);

    #[test]
    fn message_recorder_captures_messages_across_frames_idempotently() {
        let mut harness = TestApp::default()
            .with_plugin(MessageRecorderPlugin::<SampleMessage>::default())
            .with_plugin(MessageRecorderPlugin::<SampleMessage>::default());
        harness.send(SampleMessage(10));
        harness.update();
        harness.update();
        harness.send(SampleMessage(20));
        assert_eq!(
            harness
                .assert_resource::<MessageRecorder<SampleMessage>>()
                .0,
            vec![SampleMessage(10), SampleMessage(20)]
        );
    }
}
