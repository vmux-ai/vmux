#[cfg(feature = "runtime")]
use vmux_setting::ResolvedScheme;

#[cfg(feature = "runtime")]
use super::SystemAppearanceScheme;
#[cfg(feature = "window")]
use super::{WindowPresentRequest, WindowPresented};

#[cfg(feature = "runtime")]
impl From<()> for SystemAppearanceScheme {
    fn from((): ()) -> Self {
        Self(ResolvedScheme::Dark)
    }
}

#[cfg(feature = "window")]
impl From<WindowPresentRequest<'_>> for WindowPresented {
    fn from(request: WindowPresentRequest<'_>) -> Self {
        let _ = (
            request.entity,
            request.width,
            request.height,
            request.scale,
            request.bg,
            request.pixels,
        );
        Self(true)
    }
}
