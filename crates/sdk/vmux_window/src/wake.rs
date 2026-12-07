use std::time::Duration;

#[cfg(all(feature = "winit", not(target_os = "ios")))]
use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::Resource;
#[cfg(all(feature = "winit", not(target_os = "ios")))]
use bevy_ecs::prelude::{DetectChanges, Query, Res, ResMut};
#[cfg(all(feature = "winit", not(target_os = "ios")))]
use bevy_window::Window;
#[cfg(all(feature = "winit", not(target_os = "ios")))]
use bevy_winit::{UpdateMode, WinitSettings};

#[cfg(all(feature = "winit", not(target_os = "ios")))]
#[derive(Default)]
pub struct ReactiveWakePlugin;

#[cfg(all(feature = "winit", not(target_os = "ios")))]
impl Plugin for ReactiveWakePlugin {
    fn build(&self, app: &mut App) {
        let initial = app
            .world()
            .get_resource::<ReactiveWakePolicy>()
            .copied()
            .unwrap_or_default();
        app.init_resource::<ReactiveWakePolicy>()
            .init_resource::<ReactivePowerState>()
            .insert_resource(WakeSettings(&initial).foreground(false, false))
            .add_systems(Update, sync_power_mode);
    }
}

#[derive(Resource, Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReactiveWakePolicy {
    pub focused_frame_interval: Duration,
    pub unfocused_frame_interval: Duration,
    pub hidden_frame_interval: Duration,
}

impl Default for ReactiveWakePolicy {
    fn default() -> Self {
        Self::DEFAULT
    }
}

impl ReactiveWakePolicy {
    pub const DEFAULT: Self = Self {
        focused_frame_interval: Duration::from_secs(1),
        unfocused_frame_interval: Duration::from_secs(1),
        hidden_frame_interval: Duration::from_secs(60),
    };
}

pub struct WakeSettings<'a>(pub &'a ReactiveWakePolicy);

#[cfg(all(feature = "winit", not(target_os = "ios")))]
impl WakeSettings<'_> {
    const LIVE_RESIZE_FRAME_INTERVAL: Duration = Duration::from_millis(16);

    pub fn foreground(
        &self,
        live_resize: bool,
        pointer_inside_windowed_page: bool,
    ) -> WinitSettings {
        let focused_mode = if live_resize {
            UpdateMode::Reactive {
                wait: Self::LIVE_RESIZE_FRAME_INTERVAL,
                react_to_device_events: false,
                react_to_user_events: true,
                react_to_window_events: false,
            }
        } else {
            UpdateMode::Reactive {
                wait: self.0.focused_frame_interval,
                react_to_device_events: false,
                react_to_user_events: true,
                react_to_window_events: !pointer_inside_windowed_page,
            }
        };
        WinitSettings {
            focused_mode,
            unfocused_mode: UpdateMode::reactive_low_power(self.0.unfocused_frame_interval),
        }
    }

    pub fn hidden(&self) -> WinitSettings {
        WinitSettings {
            focused_mode: UpdateMode::reactive_low_power(self.0.hidden_frame_interval),
            unfocused_mode: UpdateMode::reactive_low_power(self.0.hidden_frame_interval),
        }
    }
}

#[cfg(all(feature = "winit", not(target_os = "ios")))]
#[derive(Resource, Default)]
struct ReactivePowerState {
    all_hidden: Option<bool>,
}

#[cfg(all(feature = "winit", not(target_os = "ios")))]
fn sync_power_mode(
    policy: Res<ReactiveWakePolicy>,
    mut state: ResMut<ReactivePowerState>,
    mut settings: ResMut<WinitSettings>,
    windows: Query<&Window>,
) {
    let all_hidden = windows.iter().all(|window| !window.visible);
    if state.all_hidden == Some(all_hidden) && !policy.is_changed() {
        return;
    }
    state.all_hidden = Some(all_hidden);
    let next = if all_hidden {
        WakeSettings(&policy).hidden()
    } else {
        WakeSettings(&policy).foreground(false, false)
    };
    if settings.focused_mode != next.focused_mode || settings.unfocused_mode != next.unfocused_mode
    {
        *settings = next;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_intervals_match_reactive_budget() {
        let policy = ReactiveWakePolicy::default();
        assert_eq!(policy.focused_frame_interval, Duration::from_secs(1));
        assert_eq!(policy.unfocused_frame_interval, Duration::from_secs(1));
        assert_eq!(policy.hidden_frame_interval, Duration::from_secs(60));
    }

    #[cfg(all(feature = "winit", not(target_os = "ios")))]
    #[test]
    fn foreground_and_hidden_settings_use_reactive_modes() {
        let policy = ReactiveWakePolicy::default();

        let idle = WakeSettings(&policy).foreground(false, false);
        assert_eq!(
            idle.focused_mode,
            UpdateMode::Reactive {
                wait: Duration::from_secs(1),
                react_to_device_events: false,
                react_to_user_events: true,
                react_to_window_events: true,
            }
        );
        assert_eq!(
            idle.unfocused_mode,
            UpdateMode::reactive_low_power(Duration::from_secs(1))
        );

        let resize = WakeSettings(&policy).foreground(true, false);
        assert_eq!(
            resize.focused_mode,
            UpdateMode::Reactive {
                wait: Duration::from_millis(16),
                react_to_device_events: false,
                react_to_user_events: true,
                react_to_window_events: false,
            }
        );

        let pointer = WakeSettings(&policy).foreground(false, true);
        assert_eq!(
            pointer.focused_mode,
            UpdateMode::Reactive {
                wait: Duration::from_secs(1),
                react_to_device_events: false,
                react_to_user_events: true,
                react_to_window_events: false,
            }
        );

        let hidden = WakeSettings(&policy).hidden();
        assert_eq!(
            hidden.focused_mode,
            UpdateMode::reactive_low_power(Duration::from_secs(60))
        );
        assert_eq!(
            hidden.unfocused_mode,
            UpdateMode::reactive_low_power(Duration::from_secs(60))
        );
    }

    #[cfg(all(feature = "winit", not(target_os = "ios")))]
    #[test]
    fn plugin_syncs_winit_settings_with_window_visibility() {
        let mut app = App::new();
        app.add_plugins(ReactiveWakePlugin);

        let policy = *app.world().resource::<ReactiveWakePolicy>();
        let initial = app.world().resource::<WinitSettings>();
        assert_eq!(
            initial.focused_mode,
            WakeSettings(&policy).foreground(false, false).focused_mode
        );

        let window = app.world_mut().spawn(Window::default()).id();
        app.update();
        let visible = app.world().resource::<WinitSettings>();
        assert_eq!(
            visible.focused_mode,
            WakeSettings(&policy).foreground(false, false).focused_mode
        );

        app.world_mut().get_mut::<Window>(window).unwrap().visible = false;
        app.update();
        let hidden = app.world().resource::<WinitSettings>();
        assert_eq!(
            hidden.focused_mode,
            WakeSettings(&policy).hidden().focused_mode
        );
        assert_eq!(
            hidden.unfocused_mode,
            WakeSettings(&policy).hidden().unfocused_mode
        );

        app.world_mut().get_mut::<Window>(window).unwrap().visible = true;
        app.update();
        let restored = app.world().resource::<WinitSettings>();
        assert_eq!(
            restored.focused_mode,
            WakeSettings(&policy).foreground(false, false).focused_mode
        );

        let throttled = WakeSettings(&policy).foreground(false, true);
        *app.world_mut().resource_mut::<WinitSettings>() = throttled.clone();
        app.update();
        assert_eq!(
            app.world().resource::<WinitSettings>().focused_mode,
            throttled.focused_mode
        );

        let resizing = WakeSettings(&policy).foreground(true, false);
        *app.world_mut().resource_mut::<WinitSettings>() = resizing.clone();
        app.update();
        assert_eq!(
            app.world().resource::<WinitSettings>().focused_mode,
            resizing.focused_mode
        );
    }
}
