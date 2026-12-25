#[cfg(feature = "development")]
use bevy_app::{App, Plugin};

#[cfg(feature = "ci-runtime")]
pub use ci::{CiPlugin, CiRun, Feature as CiFeature};

#[cfg(feature = "development")]
pub mod architecture;
#[cfg(feature = "development")]
pub mod check;
#[cfg(feature = "ci-runtime")]
mod ci;
#[cfg(all(feature = "development", feature = "ci-syntax"))]
mod ci_changes;
#[cfg(feature = "development")]
mod ci_scope;
#[cfg(feature = "development")]
mod compiler_lint;
#[cfg(feature = "development")]
mod dispatch;
#[cfg(feature = "ci-runtime")]
mod storage;

pub type Result<T> = vmux_dx::Result<T>;

#[cfg(feature = "development")]
pub struct CiWorkflowPlugin;

#[cfg(feature = "development")]
impl Plugin for CiWorkflowPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            CiPlugin,
            check::CheckPlugin,
            compiler_lint::CompilerLintPlugin,
            dispatch::DispatchPlugin,
        ));
    }
}
