pub use routing::HostedPagePlugin;
pub use vmux_contract::layout::surface::{
    HandoffCommitSet, HostedSurface as Surface, RetiredSurface, StackSurface, SurfaceBlocked,
    SurfaceCancelRequest, SurfaceHandoff, SurfaceHandoffFailed, SurfaceInteractionRestore,
    SurfacePaintReady, SurfacePresentationReady, SurfaceTransitionReady,
};

mod handoff;
mod routing;
#[cfg(test)]
mod tests;
