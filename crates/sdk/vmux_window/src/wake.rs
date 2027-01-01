use std::time::Duration;

use bevy_ecs::prelude::Component;
#[cfg(feature = "winit")]
use bevy_winit::{UpdateMode, WinitSettings};

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReactiveWakeMode {
    Foreground {
        live_resize: bool,
        pointer_inside_windowed_page: bool,
    },
    Hidden,
}

impl ReactiveWakeMode {
    pub const FOREGROUND: Self = Self::Foreground {
        live_resize: false,
        pointer_inside_windowed_page: false,
    };
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReactiveWakeRequest {
    pub policy: ReactiveWakePolicy,
    pub mode: ReactiveWakeMode,
}

#[cfg(feature = "winit")]
const LIVE_RESIZE_FRAME_INTERVAL: Duration = Duration::from_millis(16);

#[cfg(feature = "winit")]
impl From<ReactiveWakeRequest> for WinitSettings {
    fn from(request: ReactiveWakeRequest) -> Self {
        let ReactiveWakeRequest { policy, mode } = request;
        match mode {
            ReactiveWakeMode::Foreground {
                live_resize,
                pointer_inside_windowed_page,
            } => {
                let focused_mode = if live_resize {
                    UpdateMode::Reactive {
                        wait: LIVE_RESIZE_FRAME_INTERVAL,
                        react_to_device_events: false,
                        react_to_user_events: true,
                        react_to_window_events: false,
                    }
                } else {
                    UpdateMode::Reactive {
                        wait: policy.focused_frame_interval,
                        react_to_device_events: false,
                        react_to_user_events: true,
                        react_to_window_events: !pointer_inside_windowed_page,
                    }
                };
                Self {
                    focused_mode,
                    unfocused_mode: UpdateMode::reactive_low_power(policy.unfocused_frame_interval),
                }
            }
            ReactiveWakeMode::Hidden => Self {
                focused_mode: UpdateMode::reactive_low_power(policy.hidden_frame_interval),
                unfocused_mode: UpdateMode::reactive_low_power(policy.hidden_frame_interval),
            },
        }
    }
}

#[cfg(feature = "winit")]
#[derive(Component, Default)]
pub(crate) struct ReactivePowerState {
    pub(crate) mode: Option<ReactiveWakeMode>,
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(feature = "winit")]
    use bevy_app::App;
    #[cfg(feature = "winit")]
    use bevy_ecs::prelude::{Entity, With};
    #[cfg(feature = "winit")]
    use bevy_window::{PrimaryWindow, Window};
    #[cfg(feature = "winit")]
    use vmux_test::TestCorePlugins;

    #[test]
    fn default_intervals_match_reactive_budget() {
        let policy = ReactiveWakePolicy::default();
        assert_eq!(policy.focused_frame_interval, Duration::from_secs(1));
        assert_eq!(policy.unfocused_frame_interval, Duration::from_secs(1));
        assert_eq!(policy.hidden_frame_interval, Duration::from_secs(60));
    }

    #[cfg(feature = "winit")]
    #[test]
    fn foreground_and_hidden_settings_use_reactive_modes() {
        let policy = ReactiveWakePolicy::default();

        let idle = WinitSettings::from(ReactiveWakeRequest {
            policy,
            mode: ReactiveWakeMode::FOREGROUND,
        });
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

        let resize = WinitSettings::from(ReactiveWakeRequest {
            policy,
            mode: ReactiveWakeMode::Foreground {
                live_resize: true,
                pointer_inside_windowed_page: false,
            },
        });
        assert_eq!(
            resize.focused_mode,
            UpdateMode::Reactive {
                wait: Duration::from_millis(16),
                react_to_device_events: false,
                react_to_user_events: true,
                react_to_window_events: false,
            }
        );

        let pointer = WinitSettings::from(ReactiveWakeRequest {
            policy,
            mode: ReactiveWakeMode::Foreground {
                live_resize: false,
                pointer_inside_windowed_page: true,
            },
        });
        assert_eq!(
            pointer.focused_mode,
            UpdateMode::Reactive {
                wait: Duration::from_secs(1),
                react_to_device_events: false,
                react_to_user_events: true,
                react_to_window_events: false,
            }
        );

        let hidden = WinitSettings::from(ReactiveWakeRequest {
            policy,
            mode: ReactiveWakeMode::Hidden,
        });
        assert_eq!(
            hidden.focused_mode,
            UpdateMode::reactive_low_power(Duration::from_secs(60))
        );
        assert_eq!(
            hidden.unfocused_mode,
            UpdateMode::reactive_low_power(Duration::from_secs(60))
        );
    }

    #[cfg(feature = "winit")]
    #[test]
    fn plugin_syncs_winit_settings_with_window_visibility() {
        let mut app = App::new();
        app.add_plugins((
            TestCorePlugins,
            crate::WindowPlugin::from(crate::HostConfig {
                title: "Wake".into(),
                headless: true,
                ..Default::default()
            }),
        ));

        let policy = *app
            .world_mut()
            .query::<&ReactiveWakePolicy>()
            .single(app.world())
            .expect("single ReactiveWakePolicy");
        let initial = app.world().resource::<WinitSettings>();
        assert_eq!(
            initial.focused_mode,
            WinitSettings::from(ReactiveWakeRequest {
                policy,
                mode: ReactiveWakeMode::FOREGROUND,
            })
            .focused_mode
        );

        let window = app
            .world_mut()
            .query_filtered::<Entity, With<PrimaryWindow>>()
            .single(app.world())
            .expect("primary window");
        app.update();
        let visible = app.world().resource::<WinitSettings>();
        assert_eq!(
            visible.focused_mode,
            WinitSettings::from(ReactiveWakeRequest {
                policy,
                mode: ReactiveWakeMode::FOREGROUND,
            })
            .focused_mode
        );

        app.world_mut().get_mut::<Window>(window).unwrap().visible = false;
        app.update();
        let hidden = app.world().resource::<WinitSettings>();
        assert_eq!(
            hidden.focused_mode,
            WinitSettings::from(ReactiveWakeRequest {
                policy,
                mode: ReactiveWakeMode::Hidden,
            })
            .focused_mode
        );
        assert_eq!(
            hidden.unfocused_mode,
            WinitSettings::from(ReactiveWakeRequest {
                policy,
                mode: ReactiveWakeMode::Hidden,
            })
            .unfocused_mode
        );

        app.world_mut().get_mut::<Window>(window).unwrap().visible = true;
        app.update();
        let restored = app.world().resource::<WinitSettings>();
        assert_eq!(
            restored.focused_mode,
            WinitSettings::from(ReactiveWakeRequest {
                policy,
                mode: ReactiveWakeMode::FOREGROUND,
            })
            .focused_mode
        );

        let throttled = WinitSettings::from(ReactiveWakeRequest {
            policy,
            mode: ReactiveWakeMode::Foreground {
                live_resize: false,
                pointer_inside_windowed_page: true,
            },
        });
        *app.world_mut().resource_mut::<WinitSettings>() = throttled.clone();
        app.update();
        assert_eq!(
            app.world().resource::<WinitSettings>().focused_mode,
            throttled.focused_mode
        );

        let resizing = WinitSettings::from(ReactiveWakeRequest {
            policy,
            mode: ReactiveWakeMode::Foreground {
                live_resize: true,
                pointer_inside_windowed_page: false,
            },
        });
        *app.world_mut().resource_mut::<WinitSettings>() = resizing.clone();
        app.update();
        assert_eq!(
            app.world().resource::<WinitSettings>().focused_mode,
            resizing.focused_mode
        );
    }
}
