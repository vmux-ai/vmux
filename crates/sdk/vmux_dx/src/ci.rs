#[cfg(feature = "ci")]
use bevy_app::{App, Plugin};

#[cfg(feature = "ci-runtime")]
pub use runtime::{CiPlugin, CiRun, Feature as CiFeature};

#[cfg(feature = "ci")]
pub mod architecture;
#[cfg(feature = "ci")]
pub mod check;
#[cfg(all(feature = "ci", feature = "ci-syntax"))]
mod ci_changes;
#[cfg(feature = "ci")]
mod ci_scope;
#[cfg(feature = "ci")]
mod compiler_lint;
#[cfg(feature = "ci")]
mod dispatch;
#[cfg(feature = "ci-runtime")]
mod runtime;
#[cfg(feature = "ci-runtime")]
mod storage;

#[cfg(feature = "ci")]
pub struct CiWorkflowPlugin;

#[cfg(feature = "ci")]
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
