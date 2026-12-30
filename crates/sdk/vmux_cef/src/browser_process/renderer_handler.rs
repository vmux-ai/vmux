use std::cell::Cell;
use std::mem;
use std::os::raw::c_int;
use std::ptr;
use std::rc::Rc as StdRc;
use std::sync::Arc;

use bevy_ecs::prelude::Entity;
use bevy_math::Vec2;
use cef::rc::{Rc, RcImpl};
use cef::*;

pub type TextureWake = Arc<dyn Fn() + Send + Sync + 'static>;
pub type SharedViewSize = StdRc<Cell<Vec2>>;
pub type SharedDeviceScaleFactor = StdRc<Cell<f32>>;

pub struct RenderHandlerBuilder {
    object: *mut RcImpl<sys::cef_render_handler_t, Self>,
    webview: Entity,
    texture_wake: Option<TextureWake>,
    size: SharedViewSize,
    device_scale: SharedDeviceScaleFactor,
}

impl
    From<(
        Entity,
        Option<TextureWake>,
        SharedViewSize,
        SharedDeviceScaleFactor,
    )> for RenderHandlerBuilder
{
    fn from(
        (webview, texture_wake, size, device_scale): (
            Entity,
            Option<TextureWake>,
            SharedViewSize,
            SharedDeviceScaleFactor,
        ),
    ) -> Self {
        Self {
            object: ptr::null_mut(),
            webview,
            texture_wake,
            size,
            device_scale,
        }
    }
}

impl Rc for RenderHandlerBuilder {
    fn as_base(&self) -> &sys::cef_base_ref_counted_t {
        unsafe {
            let base = &*self.object;
            mem::transmute(&base.cef_object)
        }
    }
}

impl WrapRenderHandler for RenderHandlerBuilder {
    fn wrap_rc(&mut self, object: *mut RcImpl<sys::_cef_render_handler_t, Self>) {
        self.object = object;
    }
}

impl Clone for RenderHandlerBuilder {
    fn clone(&self) -> Self {
        let object = unsafe {
            let rc_impl = &mut *self.object;
            rc_impl.interface.add_ref();
            rc_impl
        };
        Self {
            object,
            webview: self.webview,
            texture_wake: self.texture_wake.clone(),
            size: self.size.clone(),
            device_scale: self.device_scale.clone(),
        }
    }
}

impl ImplRenderHandler for RenderHandlerBuilder {
    fn view_rect(&self, _browser: Option<&mut Browser>, rect: Option<&mut cef::Rect>) {
        if let Some(rect) = rect {
            let size = self.size.get();
            rect.width = size.x as _;
            rect.height = size.y as _;
        }
    }

    fn screen_info(
        &self,
        _browser: Option<&mut Browser>,
        screen_info: Option<&mut ScreenInfo>,
    ) -> c_int {
        let Some(si) = screen_info else {
            return 0;
        };
        let scale = self.device_scale.get();
        if !scale.is_finite() || scale <= 0.0 {
            return 0;
        }
        let out = ScreenInfo {
            device_scale_factor: scale,
            ..Default::default()
        };
        *si = out;
        1
    }

    #[inline]
    fn get_raw(&self) -> *mut sys::_cef_render_handler_t {
        self.object.cast()
    }
}
