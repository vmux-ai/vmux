use bevy_app::{PluginGroup, PluginGroupBuilder};
use vmux_ecs::{
    OperationPlugin, PrimitivesPlugin, ScheduleExecutorPlugin, ShutdownPlugin, UiIpcPlugin,
};
use vmux_time::TimePlugin;

use crate::TestPagePlugin;

pub struct TestCorePlugins;

impl PluginGroup for TestCorePlugins {
    fn build(self) -> PluginGroupBuilder {
        PluginGroupBuilder::start::<Self>()
            .add(ScheduleExecutorPlugin::default())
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
    use bevy_app::{App, PluginGroup};
    use vmux_ecs::{
        OperationPlugin, PrimitivesPlugin, ScheduleExecutorPlugin, ShutdownPlugin, UiIpcPlugin,
    };
    use vmux_time::{Clock, TimePlugin};

    use super::TestCorePlugins;
    use crate::{TestAppExt, TestPagePlugin};

    #[test]
    fn test_core_plugins_compose_and_finish_cleanly() {
        let mut app = App::new();
        let clock = Clock::fake(42_000);
        app.insert_resource(clock.clone());
        app.add_plugins(TestCorePlugins);
        app.try_finish_composition()
            .expect("TestCorePlugins must finish without missing plugin dependencies");
        app.update();

        assert!(app.is_plugin_added::<ScheduleExecutorPlugin>());
        assert!(app.is_plugin_added::<TimePlugin>());
        assert!(app.is_plugin_added::<PrimitivesPlugin>());
        assert!(app.is_plugin_added::<OperationPlugin>());
        assert!(app.is_plugin_added::<ShutdownPlugin>());
        assert!(app.is_plugin_added::<UiIpcPlugin>());
        assert!(app.is_plugin_added::<TestPagePlugin>());
        assert_eq!(app.assert_resource::<Clock>().unix_millis(), 42_000);
    }

    #[test]
    fn test_core_plugins_support_group_overrides_and_disabling() {
        let mut app = App::new();
        app.add_plugins(
            TestCorePlugins
                .set(ScheduleExecutorPlugin::multi_threaded())
                .disable::<TestPagePlugin>(),
        );
        app.try_finish_composition()
            .expect("customized TestCorePlugins must finish cleanly");
        app.update();

        assert!(app.is_plugin_added::<ScheduleExecutorPlugin>());
        assert!(app.is_plugin_added::<TimePlugin>());
        assert!(app.is_plugin_added::<OperationPlugin>());
        assert!(!app.is_plugin_added::<TestPagePlugin>());
    }
}
