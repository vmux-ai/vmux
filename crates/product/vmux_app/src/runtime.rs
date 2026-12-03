#[cfg(feature = "menu")]
use bevy_app::PreUpdate;
use bevy_app::{App, Plugin};
#[cfg(feature = "menu")]
use bevy_ecs::prelude::{Commands, Res};

pub struct VmuxRuntimePlugin;

impl Plugin for VmuxRuntimePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            vmux_flex::WindowViewportPlugin,
            vmux_ecs::profile::ProfilePlugin,
            vmux_ecs::page::PagePlugin,
            vmux_runner::WinitWakePlugin,
        ));
        #[cfg(feature = "menu")]
        app.add_systems(PreUpdate, sync_menu_wake);
    }
}

#[cfg(feature = "menu")]
fn sync_menu_wake(
    job_wake: Option<Res<vmux_ecs::JobWake>>,
    menu_wake: Option<Res<vmux_menu::MenuWake>>,
    mut commands: Commands,
) {
    let Some(job_wake) = job_wake else {
        return;
    };
    if menu_wake
        .as_ref()
        .is_some_and(|current| current.0.will_wake(&job_wake.0))
    {
        return;
    }
    commands.insert_resource(vmux_menu::MenuWake(job_wake.0.clone()));
}
