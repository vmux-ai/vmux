use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::{Changed, Entity, IntoScheduleConfigs, NonSend, Query};

use crate::core::prelude::{Browsers, set_audio_muted};
use crate::prelude::AudioMuted;

pub(super) struct AudioMutePlugin;

impl Plugin for AudioMutePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, sync_audio_mute.run_if(any_changed_audio_mute));
    }
}

fn any_changed_audio_mute(audio_mute: Query<&AudioMuted, Changed<AudioMuted>>) -> bool {
    !audio_mute.is_empty()
}

fn sync_audio_mute(
    browsers: NonSend<Browsers>,
    audio_mute: Query<(Entity, &AudioMuted), Changed<AudioMuted>>,
) {
    for (entity, mute) in audio_mute.iter() {
        set_audio_muted(&browsers, &entity, mute.0);
    }
}
