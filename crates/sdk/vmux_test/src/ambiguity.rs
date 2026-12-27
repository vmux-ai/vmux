use bevy_app::{App, Plugin, PluginsState};
use bevy_ecs::schedule::{InternedScheduleLabel, LogLevel, Schedules};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScheduleAmbiguityPlugin {
    pub level: LogLevel,
}

impl ScheduleAmbiguityPlugin {
    pub const ERROR: Self = Self {
        level: LogLevel::Error,
    };
    pub const WARN: Self = Self {
        level: LogLevel::Warn,
    };
    pub const IGNORE: Self = Self {
        level: LogLevel::Ignore,
    };
}

impl Default for ScheduleAmbiguityPlugin {
    fn default() -> Self {
        Self::ERROR
    }
}

impl From<LogLevel> for ScheduleAmbiguityPlugin {
    fn from(level: LogLevel) -> Self {
        Self { level }
    }
}

impl Plugin for ScheduleAmbiguityPlugin {
    fn build(&self, app: &mut App) {
        let Some(mut schedules) = app.world_mut().get_resource_mut::<Schedules>() else {
            return;
        };
        for (_, schedule) in schedules.iter_mut() {
            let mut settings = schedule.get_build_settings();
            settings.ambiguity_detection = self.level;
            schedule.set_build_settings(settings);
        }
    }

    fn finish(&self, app: &mut App) {
        let Some(mut schedules) = app.world_mut().get_resource_mut::<Schedules>() else {
            return;
        };
        for (_, schedule) in schedules.iter_mut() {
            let mut settings = schedule.get_build_settings();
            settings.ambiguity_detection = self.level;
            schedule.set_build_settings(settings);
        }
    }

    fn is_unique(&self) -> bool {
        false
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ScheduleAmbiguityReport;

impl TryFrom<&mut App> for ScheduleAmbiguityReport {
    type Error = Vec<String>;

    fn try_from(app: &mut App) -> Result<Self, Self::Error> {
        match app.plugins_state() {
            PluginsState::Ready => {
                app.finish();
                app.cleanup();
            }
            PluginsState::Finished => {
                app.cleanup();
            }
            PluginsState::Adding | PluginsState::Cleaned => {}
        }
        let labels: Vec<InternedScheduleLabel> = app
            .world()
            .get_resource::<Schedules>()
            .map(|schedules| {
                schedules
                    .iter()
                    .map(|(_, schedule)| schedule.label())
                    .collect()
            })
            .unwrap_or_default();
        let mut errors = Vec::new();
        for label in labels {
            let _ = app.world_mut().try_schedule_scope(label, |world, schedule| {
                let mut settings = schedule.get_build_settings();
                settings.ambiguity_detection = LogLevel::Error;
                schedule.set_build_settings(settings);
                if let Err(error) = schedule.initialize(world) {
                    errors.push(format!(
                        "{label:?}: {}",
                        error.to_string(schedule.graph(), world)
                    ));
                    return;
                }
                let conflicts = schedule.graph().conflicting_systems().len();
                if conflicts > 0 {
                    errors.push(format!(
                        "{label:?}: {conflicts} pairs of systems with conflicting data access have indeterminate execution order"
                    ));
                }
            });
        }
        if errors.is_empty() {
            Ok(Self)
        } else {
            errors.sort();
            Err(errors)
        }
    }
}
