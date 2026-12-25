use std::marker::PhantomData;

use bevy_app::{App, Plugin};
use bevy_ecs::prelude::Component;

use crate::registry::{ToolInput, ToolInputRegistration};

#[derive(Component, Clone, Copy)]
pub(crate) struct RegisteredToolInput(pub(crate) ToolInputRegistration);

pub struct ToolInputPlugin<T: ToolInput>(PhantomData<fn() -> T>);

impl<T: ToolInput> Default for ToolInputPlugin<T> {
    fn default() -> Self {
        Self(PhantomData)
    }
}

impl<T: ToolInput> Plugin for ToolInputPlugin<T> {
    fn is_unique(&self) -> bool {
        false
    }

    fn build(&self, app: &mut App) {
        let registration = ToolInputRegistration::of::<T>();
        let already_registered = app
            .world_mut()
            .query::<&RegisteredToolInput>()
            .iter(app.world())
            .any(|entry| entry.0.name == registration.name);
        if !already_registered {
            app.world_mut().spawn(RegisteredToolInput(registration));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy_ecs::prelude::{Entity, Name};
    use serde::Deserialize;
    use serde_json::json;
    use vmux_ecs::JsonArguments;
    use vmux_feature::manifest::{FeatureManifest, FeatureManifestSource, FeaturePlugin};

    use crate::registry::{ToolDispatchError, ToolInvocation, ToolRegistryPlugin};

    struct TestFeature;

    impl FeatureManifestSource for TestFeature {
        const SOURCE: &'static str = r#"(
            tools: [
                (name: "alpha", description: "Alpha", input_schema: (type: Object)),
                (name: "beta", description: "Beta", input_schema: (type: Object)),
            ],
        )"#;

        fn cache() -> &'static std::sync::OnceLock<FeatureManifest> {
            static CACHE: std::sync::OnceLock<FeatureManifest> = std::sync::OnceLock::new();
            &CACHE
        }
    }

    #[crate::input]
    #[derive(Component, Debug, Deserialize, PartialEq, Eq)]
    struct AlphaTool {
        label: String,
    }

    #[crate::input]
    #[derive(Component, Debug, Deserialize, PartialEq, Eq)]
    struct BetaTool {
        count: u32,
    }

    fn invoke(app: &mut App, name: &str, args: serde_json::Value) -> Entity {
        let entity = app
            .world_mut()
            .spawn((
                ToolInvocation,
                Name::new(name.to_string()),
                JsonArguments(args),
            ))
            .id();
        app.update();
        entity
    }

    #[test]
    fn separate_apps_only_parse_their_own_registered_tool_inputs() {
        let mut alpha_app = App::new();
        alpha_app.add_plugins((
            vmux_feature::RegistryPlugin,
            FeaturePlugin::<TestFeature>::default(),
            ToolRegistryPlugin,
            ToolInputPlugin::<AlphaTool>::default(),
            ToolInputPlugin::<AlphaTool>::default(),
        ));
        alpha_app.finish();

        let mut beta_app = App::new();
        beta_app.add_plugins((
            vmux_feature::RegistryPlugin,
            FeaturePlugin::<TestFeature>::default(),
            ToolRegistryPlugin,
            ToolInputPlugin::<BetaTool>::default(),
        ));
        beta_app.finish();

        assert_eq!(
            alpha_app
                .world_mut()
                .query::<&RegisteredToolInput>()
                .iter(alpha_app.world())
                .count(),
            1
        );

        let alpha_ok = invoke(&mut alpha_app, "alpha", json!({"label": "hi"}));
        assert_eq!(
            alpha_app.world().get::<AlphaTool>(alpha_ok),
            Some(&AlphaTool {
                label: "hi".to_string()
            })
        );
        let alpha_missing = invoke(&mut alpha_app, "beta", json!({"count": 3}));
        assert!(
            alpha_app
                .world()
                .get::<ToolDispatchError>(alpha_missing)
                .is_some_and(|error| error.0.contains("no registered input parser"))
        );

        let beta_ok = invoke(&mut beta_app, "beta", json!({"count": 7}));
        assert_eq!(
            beta_app.world().get::<BetaTool>(beta_ok),
            Some(&BetaTool { count: 7 })
        );
        let beta_missing = invoke(&mut beta_app, "alpha", json!({"label": "hi"}));
        assert!(
            beta_app
                .world()
                .get::<ToolDispatchError>(beta_missing)
                .is_some_and(|error| error.0.contains("no registered input parser"))
        );
    }
}
