use bevy_app::{App, Plugin};
use bevy_ecs::prelude::*;
use vmux_dx::{PackagingHookOutcome, VerifyBundleHook};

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
    if event.context.config.targets.uses_macos_app_bundle()
        && event
            .context
            .config
            .packaging
            .as_ref()
            .and_then(|pkg| pkg.cef.as_ref())
            .is_none()
        && let Ok(mut outcome) = outcomes.get_mut(event.entity)
    {
        outcome
            .errors
            .push("Vmux desktop macOS app bundle requires [packaging.cef] in vmux.toml".into());
    }
}
