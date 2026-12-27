use bevy_app::{PluginGroup, PluginGroupBuilder};
use vmux_ecs::{
    ErrorHandlerPlugin, OperationPlugin, PrimitivesPlugin, ScheduleExecutorPlugin, ShutdownPlugin,
    UiIpcPlugin,
};
use vmux_time::TimePlugin;

use crate::{ScheduleAmbiguityPlugin, TestPagePlugin};

pub struct TestCorePlugins;

impl PluginGroup for TestCorePlugins {
    fn build(self) -> PluginGroupBuilder {
        PluginGroupBuilder::start::<Self>()
            .add(ErrorHandlerPlugin::panic())
            .add(ScheduleExecutorPlugin::default())
            .add(ScheduleAmbiguityPlugin::IGNORE)
            .add(TimePlugin)
            .add(PrimitivesPlugin)
            .add(OperationPlugin)
            .add(ShutdownPlugin)
            .add(UiIpcPlugin)
            .add(TestPagePlugin)
    }
}

#[cfg(test)]
mod tests {
    use bevy_app::{App, PluginGroup, Update};
    use bevy_ecs::error::Result as EcsResult;
    use vmux_ecs::{
        ErrorHandlerPlugin, OperationPlugin, PrimitivesPlugin, ScheduleExecutorPlugin,
        ShutdownPlugin, UiIpcPlugin,
    };
    use vmux_time::{Clock, TimePlugin};

    use super::TestCorePlugins;
    use crate::{ScheduleAmbiguityPlugin, TestDriver, TestPagePlugin};

    fn fail_update() -> EcsResult {
        Err("test harness failure".into())
    }

    #[test]
    fn test_core_plugins_compose_and_finish_cleanly() {
        let mut app = App::new();
        let clock = Clock::fake(42_000);
        app.insert_resource(clock.clone());
        app.add_plugins(TestCorePlugins);
        TestDriver(&mut app)
            .try_finish_composition()
            .expect("TestCorePlugins must finish without missing plugin dependencies");
        app.update();

        assert!(app.is_plugin_added::<ErrorHandlerPlugin>());
        assert!(app.is_plugin_added::<ScheduleExecutorPlugin>());
        assert!(app.is_plugin_added::<ScheduleAmbiguityPlugin>());
        assert!(app.is_plugin_added::<TimePlugin>());
        assert!(app.is_plugin_added::<PrimitivesPlugin>());
        assert!(app.is_plugin_added::<OperationPlugin>());
        assert!(app.is_plugin_added::<ShutdownPlugin>());
        assert!(app.is_plugin_added::<UiIpcPlugin>());
        assert!(app.is_plugin_added::<TestPagePlugin>());
        assert_eq!(
            TestDriver(&mut app)
                .assert_resource::<Clock>()
                .unix_millis(),
            42_000
        );
    }

    #[test]
    fn test_core_plugins_support_group_overrides_and_disabling() {
        let mut app = App::new();
        app.add_plugins(
            TestCorePlugins
                .set(ErrorHandlerPlugin::warn())
                .set(ScheduleExecutorPlugin::multi_threaded())
                .set(ScheduleAmbiguityPlugin::ERROR)
                .disable::<TestPagePlugin>(),
        )
        .add_systems(Update, fail_update);
        TestDriver(&mut app)
            .try_finish_composition()
            .expect("customized TestCorePlugins must finish cleanly");
        app.update();

        assert!(app.is_plugin_added::<ErrorHandlerPlugin>());
        assert!(app.is_plugin_added::<ScheduleExecutorPlugin>());
        assert!(app.is_plugin_added::<ScheduleAmbiguityPlugin>());
        assert!(app.is_plugin_added::<TimePlugin>());
        assert!(app.is_plugin_added::<OperationPlugin>());
        assert!(!app.is_plugin_added::<TestPagePlugin>());
    }

    #[test]
    #[should_panic(expected = "test harness failure")]
    fn test_core_plugins_panics_on_fallible_system_error() {
        let mut app = App::new();
        app.add_plugins(TestCorePlugins)
            .add_systems(Update, fail_update);
        app.update();
    }
}
