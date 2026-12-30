use std::mem;
use std::os::raw::c_int;
use std::ptr;
use std::sync::atomic::{AtomicUsize, Ordering};

use bevy_ecs::prelude::Entity;
use cef::rc::{Rc, RcImpl};
use cef::{
    Browser, BrowserSettings, CefString, Client, DictionaryValue, Frame, ImplLifeSpanHandler,
    PopupFeatures, WindowInfo, WindowOpenDisposition, WrapLifeSpanHandler, sys,
};
use vmux_ecs::channel::ChannelSender;

use crate::browser_process::permission_handler::{
    PendingMediaPermissions, revoke_webview_permissions_in,
};
use crate::browser_process::renderer_handler::TextureWake;

pub(crate) static OPEN_BROWSER_COUNT: AtomicUsize = AtomicUsize::new(0);

#[derive(Clone, Debug)]
pub struct WebviewPopupEvent {
    pub webview: Entity,
    pub target_url: String,
}

pub type WebviewPopupSenderInner = ChannelSender<WebviewPopupEvent>;

pub struct LifeSpanHandlerBuilder {
    object: *mut RcImpl<sys::_cef_life_span_handler_t, Self>,
    webview: Entity,
    tx: WebviewPopupSenderInner,
    permissions: PendingMediaPermissions,
    wake: Option<TextureWake>,
}

impl
    From<(
        Entity,
        WebviewPopupSenderInner,
        PendingMediaPermissions,
        Option<TextureWake>,
    )> for LifeSpanHandlerBuilder
{
    fn from(
        (webview, tx, permissions, wake): (
            Entity,
            WebviewPopupSenderInner,
            PendingMediaPermissions,
            Option<TextureWake>,
        ),
    ) -> Self {
        Self {
            object: ptr::null_mut(),
            webview,
            tx,
            permissions,
            wake,
        }
    }
}

impl Rc for LifeSpanHandlerBuilder {
    fn as_base(&self) -> &sys::cef_base_ref_counted_t {
        unsafe {
            let base = &*self.object;
            mem::transmute(&base.cef_object)
        }
    }
}

impl Clone for LifeSpanHandlerBuilder {
    fn clone(&self) -> Self {
        let object = unsafe {
            let rc_impl = &mut *self.object;
            rc_impl.interface.add_ref();
            rc_impl
        };
        Self {
            object,
            webview: self.webview,
            tx: self.tx.clone(),
            permissions: self.permissions.clone(),
            wake: self.wake.clone(),
        }
    }
}

impl WrapLifeSpanHandler for LifeSpanHandlerBuilder {
    fn wrap_rc(&mut self, object: *mut RcImpl<sys::_cef_life_span_handler_t, Self>) {
        self.object = object;
    }
}

impl ImplLifeSpanHandler for LifeSpanHandlerBuilder {
    fn on_after_created(&self, _browser: Option<&mut Browser>) {
        OPEN_BROWSER_COUNT.fetch_add(1, Ordering::AcqRel);
    }

    fn on_before_popup(
        &self,
        _browser: Option<&mut Browser>,
        _frame: Option<&mut Frame>,
        _popup_id: c_int,
        target_url: Option<&CefString>,
        _target_frame_name: Option<&CefString>,
        _target_disposition: WindowOpenDisposition,
        _user_gesture: c_int,
        _popup_features: Option<&PopupFeatures>,
        _window_info: Option<&mut WindowInfo>,
        _client: Option<&mut Option<Client>>,
        _settings: Option<&mut BrowserSettings>,
        _extra_info: Option<&mut Option<DictionaryValue>>,
        _no_javascript_access: Option<&mut c_int>,
    ) -> c_int {
        let url = target_url.map(|u| u.to_string()).unwrap_or_default();
        let _ = self.tx.send(WebviewPopupEvent {
            webview: self.webview,
            target_url: url,
        });
        if let Some(wake) = &self.wake {
            wake();
        }
        1
    }

    fn on_before_close(&self, _browser: Option<&mut Browser>) {
        revoke_webview_permissions_in(&self.permissions, self.webview);
        let _ = OPEN_BROWSER_COUNT.try_update(Ordering::AcqRel, Ordering::Acquire, |count| {
            count.checked_sub(1)
        });
        if let Some(wake) = &self.wake {
            wake();
        }
    }

    fn get_raw(&self) -> *mut sys::_cef_life_span_handler_t {
        self.object.cast()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn browser_close_wakes_bevy() {
        let wakes = Arc::new(AtomicUsize::new(0));
        let wakes_for_callback = Arc::clone(&wakes);
        let wake: TextureWake = Arc::new(move || {
            wakes_for_callback.fetch_add(1, Ordering::Relaxed);
        });
        let (tx, _) = ChannelSender::unbounded();
        let handler = LifeSpanHandlerBuilder {
            object: ptr::null_mut(),
            webview: Entity::PLACEHOLDER,
            tx,
            permissions: PendingMediaPermissions::default(),
            wake: Some(wake),
        };

        let before = OPEN_BROWSER_COUNT.load(Ordering::Acquire);
        handler.on_after_created(None);
        assert_eq!(OPEN_BROWSER_COUNT.load(Ordering::Acquire), before + 1);
        handler.on_before_close(None);

        assert_eq!(wakes.load(Ordering::Relaxed), 1);
        assert_eq!(OPEN_BROWSER_COUNT.load(Ordering::Acquire), before);
    }
}
