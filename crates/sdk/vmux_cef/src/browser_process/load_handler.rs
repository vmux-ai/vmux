use std::mem;
use std::os::raw::c_int;
use std::ptr;
use std::time::Instant;

use bevy_ecs::prelude::{Entity, Message};
use cef::rc::{Rc, RcImpl};
use cef::{Browser, Frame, ImplFrame, ImplLoadHandler, TransitionType, WrapLoadHandler, sys};
use vmux_ecs::channel::ChannelSender;
use vmux_time::ClockHandle;

use crate::browser_process::client_handler::{
    BinIpcContext, BinIpcLoadingIdentity, BinIpcNav, BinIpcRevision,
};
use crate::browser_process::load_transition::{
    TransitionCore, TransitionQualifiers, decode as decode_transition,
};
use crate::browser_process::renderer_handler::TextureWake;
use crate::v8::cef_string_into_string;

#[derive(Clone, Debug, Message)]
pub struct WebviewLoadingStateEvent {
    pub at: Instant,
    pub webview: Entity,
    pub surface_generation: u64,
    pub navigation_epoch: u64,
    pub is_loading: bool,
    pub can_go_back: bool,
    pub can_go_forward: bool,
}

pub type WebviewLoadingStateSenderInner = ChannelSender<WebviewLoadingStateEvent>;

#[derive(Clone, Debug, Message)]
pub struct WebviewCommittedNavigationEvent {
    pub at: Instant,
    pub webview: Entity,
    pub url: String,
    pub is_main_frame: bool,
    pub navigation_epoch: Option<u64>,
    pub transition: TransitionCore,
    pub qualifiers: TransitionQualifiers,
}

pub type WebviewCommittedNavigationSenderInner = ChannelSender<WebviewCommittedNavigationEvent>;

pub struct WebviewLoadHandlerBuilder {
    object: *mut RcImpl<sys::_cef_load_handler_t, Self>,
    webview: Entity,
    tx: WebviewLoadingStateSenderInner,
    nav_tx: WebviewCommittedNavigationSenderInner,
    bin_ipc_context: BinIpcContext,
    wake: Option<TextureWake>,
}

impl
    From<(
        Entity,
        WebviewLoadingStateSenderInner,
        WebviewCommittedNavigationSenderInner,
        BinIpcContext,
        Option<TextureWake>,
    )> for WebviewLoadHandlerBuilder
{
    fn from(
        (webview, tx, nav_tx, bin_ipc_context, wake): (
            Entity,
            WebviewLoadingStateSenderInner,
            WebviewCommittedNavigationSenderInner,
            BinIpcContext,
            Option<TextureWake>,
        ),
    ) -> Self {
        Self {
            object: ptr::null_mut(),
            webview,
            tx,
            nav_tx,
            bin_ipc_context,
            wake,
        }
    }
}

impl Rc for WebviewLoadHandlerBuilder {
    fn as_base(&self) -> &sys::cef_base_ref_counted_t {
        unsafe {
            let base = &*self.object;
            mem::transmute(&base.cef_object)
        }
    }
}

impl Clone for WebviewLoadHandlerBuilder {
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
            nav_tx: self.nav_tx.clone(),
            bin_ipc_context: self.bin_ipc_context.clone(),
            wake: self.wake.clone(),
        }
    }
}

impl WrapLoadHandler for WebviewLoadHandlerBuilder {
    fn wrap_rc(&mut self, object: *mut RcImpl<sys::_cef_load_handler_t, Self>) {
        self.object = object;
    }
}

impl ImplLoadHandler for WebviewLoadHandlerBuilder {
    fn on_loading_state_change(
        &self,
        _browser: Option<&mut Browser>,
        is_loading: c_int,
        can_go_back: c_int,
        can_go_forward: c_int,
    ) {
        let at = Instant::from(&ClockHandle::default());
        let loading = is_loading != 0;
        let BinIpcLoadingIdentity(surface_generation, navigation_epoch) =
            BinIpcLoadingIdentity::from(&self.bin_ipc_context);
        let _ = self.tx.send(WebviewLoadingStateEvent {
            at,
            webview: self.webview,
            surface_generation,
            navigation_epoch,
            is_loading: loading,
            can_go_back: can_go_back != 0,
            can_go_forward: can_go_forward != 0,
        });
        if let Some(wake) = &self.wake {
            wake();
        }
    }

    fn on_load_start(
        &self,
        _browser: Option<&mut Browser>,
        frame: Option<&mut Frame>,
        transition_type: TransitionType,
    ) {
        let at = Instant::from(&ClockHandle::default());
        let Some(frame) = frame else { return };
        let is_main_frame = frame.is_main() != 0;
        let url = cef_string_into_string(frame.url());
        if is_main_frame {
            let _ = BinIpcRevision::from((&self.bin_ipc_context, BinIpcNav::Commit, url.as_str()));
        }
        let (transition, qualifiers) = decode_transition(transition_type.get_raw());
        let navigation_epoch = BinIpcLoadingIdentity::from(&self.bin_ipc_context).1;
        let _ = self.nav_tx.send(WebviewCommittedNavigationEvent {
            at,
            webview: self.webview,
            url,
            is_main_frame,
            navigation_epoch: Some(navigation_epoch),
            transition,
            qualifiers,
        });
        if let Some(wake) = &self.wake {
            wake();
        }
    }

    fn get_raw(&self) -> *mut sys::_cef_load_handler_t {
        self.object.cast()
    }
}
