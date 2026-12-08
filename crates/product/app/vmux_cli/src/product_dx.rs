use bevy_app::{App, Plugin};
use bevy_ecs::prelude::*;
use vmux_dx::{PackagingHookOutcome, PackagingHookOutcomeMut, VerifyBundleHook};

pub struct ProductDxPlugin;

impl Plugin for ProductDxPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(verify_desktop_bundle);
    }
}

fn verify_desktop_bundle(
    trigger: On<VerifyBundleHook>,
    mut outcomes: Query<&mut PackagingHookOutcome>,
) {
    let event = trigger.event();
    if vmux_dx::project_config::DxProjectConfigOps(&event.context.config).uses_macos_app_bundle()
        && vmux_dx::project_config::DxProjectConfigOps(&event.context.config)
            .cef()
            .is_none()
        && let Ok(mut outcome) = outcomes.get_mut(event.entity)
    {
        PackagingHookOutcomeMut(&mut outcome)
            .record_error("Vmux desktop macOS app bundle requires [packaging.cef] in vmux.toml");
    }
}
