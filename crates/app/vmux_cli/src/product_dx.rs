use bevy_app::{App, Plugin};
use vmux_dx::{DxPackagingHook, DxPackagingHooks, PackagingContext, Result};

pub struct ProductDxPlugin;

impl Plugin for ProductDxPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<DxPackagingHooks>();
        app.world_mut()
            .resource_mut::<DxPackagingHooks>()
            .register(VmuxDesktopPackagingHook);
    }
}

struct VmuxDesktopPackagingHook;

impl DxPackagingHook for VmuxDesktopPackagingHook {
    fn name(&self) -> &'static str {
        "vmux-desktop-packaging"
    }

    fn verify_bundle(&self, context: &PackagingContext) -> Result<()> {
        if context.config.uses_macos_app_bundle() && context.config.cef().is_none() {
            return Err(
                "Vmux desktop macOS app bundle requires [packaging.cef] in vmux.toml".into(),
            );
        }
        Ok(())
    }
}
