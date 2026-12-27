use bevy_app::{App, Plugin};
use bevy_ecs::prelude::{Component, Entity};
use bevy_math::Vec2;
use bevy_reflect::std_traits::ReflectDefault;
use bevy_reflect::{Reflect, ReflectDeserialize, ReflectSerialize};
use serde::{Deserialize, Serialize};

pub(crate) struct WebviewCoreComponentsPlugin;

impl Plugin for WebviewCoreComponentsPlugin {
    fn build(&self, app: &mut App) {
        app.register_type::<WebviewSize>()
            .register_type::<WebviewSource>()
            .register_type::<WebviewWindowed>()
            .register_type::<WebviewNativeLiquidGlass>()
            .register_type::<WebviewOpaqueWindowedBackground>()
            .register_type::<WebviewWindowedNativeFocus>()
            .register_type::<WebviewMaxFrameRate>()
            .register_type::<WebviewNativeOverlay>()
            .register_type::<HistorySwipeVisualOffset>()
            .register_type::<HostWindow>()
            .register_type::<ZoomLevel>()
            .register_type::<AudioMuted>()
            .register_type::<PreloadScripts>();
        app.world_mut().spawn(CefSuppressPointerInput::default());
    }
}

#[derive(Component, Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CefSuppressPointerInput(pub bool);

#[derive(Component, Debug, Clone, Copy, Default, Reflect)]
#[reflect(Default)]
pub struct WebviewWindowed;

#[derive(Component, Debug, Clone, Copy, Default, Reflect)]
#[reflect(Default)]
pub struct WebviewNativeLiquidGlass;

#[derive(Component, Debug, Clone, Copy, Default, Reflect)]
#[reflect(Default)]
pub struct WebviewOpaqueWindowedBackground;

#[derive(Component, Debug, Clone, Copy, Default, Reflect)]
#[reflect(Default)]
pub struct WebviewWindowedNativeFocus;

#[derive(Component, Debug, Clone, Copy, Reflect)]
pub struct WebviewMaxFrameRate(pub i32);

#[derive(Component, Debug, Clone, Copy, Default, Reflect)]
#[reflect(Default)]
pub struct WebviewNativeOverlay;

#[derive(Component, Debug, Clone, Reflect)]
#[reflect(Debug)]
#[require(WebviewSize, ZoomLevel, AudioMuted, PreloadScripts)]
pub struct WebviewSource(pub String);

impl From<String> for WebviewSource {
    fn from(url: String) -> Self {
        Self(url)
    }
}

impl From<&str> for WebviewSource {
    fn from(url: &str) -> Self {
        Self(url.to_string())
    }
}

#[derive(Component, Debug, Clone)]
pub struct ResolvedWebviewUri(pub String);

#[derive(Reflect, Component, Debug, Copy, Clone, PartialEq)]
#[reflect(Debug, Default)]
#[cfg_attr(feature = "serialize", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serialize", reflect(Serialize, Deserialize))]
pub struct WebviewSize(pub Vec2);

impl Default for WebviewSize {
    fn default() -> Self {
        Self(Vec2::splat(800.0))
    }
}

#[derive(Reflect, Component, Debug, Copy, Clone, PartialEq)]
#[reflect(Debug)]
#[cfg_attr(feature = "serialize", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serialize", reflect(Serialize, Deserialize))]
pub struct HostWindow(pub Entity);

#[derive(Reflect, Component, Debug, Copy, Clone, PartialEq, Serialize, Deserialize, Default)]
#[reflect(Debug, Serialize, Deserialize, Default)]
pub struct ZoomLevel(pub f64);

#[derive(Reflect, Component, Debug, Copy, Clone, PartialEq, Default, Serialize, Deserialize)]
#[reflect(Debug, Default, Serialize, Deserialize)]
pub struct AudioMuted(pub bool);

#[derive(Reflect, Component, Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[reflect(Debug, Default, Serialize, Deserialize)]
pub struct PreloadScripts(pub Vec<String>);

impl<L, S> From<L> for PreloadScripts
where
    L: IntoIterator<Item = S>,
    S: Into<String>,
{
    fn from(scripts: L) -> Self {
        Self(scripts.into_iter().map(Into::into).collect())
    }
}

#[derive(Component, Debug, Clone, PartialEq, Default)]
pub struct PrivatePreloadScripts(pub Vec<String>);

impl<L, S> From<L> for PrivatePreloadScripts
where
    L: IntoIterator<Item = S>,
    S: Into<String>,
{
    fn from(scripts: L) -> Self {
        Self(scripts.into_iter().map(Into::into).collect())
    }
}

#[derive(Reflect, Component, Debug, Copy, Clone, PartialEq, Default)]
#[reflect(Debug, Default)]
pub struct HistorySwipeVisualOffset {
    pub offset_px: f32,
    pub progress: f32,
}

#[derive(Component, Debug, Clone, Copy, Default, Reflect)]
#[reflect(Default)]
pub struct WebviewTransparent;
