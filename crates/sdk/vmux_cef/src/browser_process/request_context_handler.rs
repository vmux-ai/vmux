use cef::rc::{Rc, RcImpl};
use cef::{ImplRequestContextHandler, WrapRequestContextHandler, sys};
use std::mem;
use std::ptr;

pub struct RequestContextHandlerBuilder {
    object: *mut RcImpl<sys::cef_request_context_handler_t, Self>,
}

impl Default for RequestContextHandlerBuilder {
    fn default() -> Self {
        Self {
            object: ptr::null_mut(),
        }
    }
}

impl From<RequestContextHandlerBuilder> for cef::RequestContextHandler {
    fn from(builder: RequestContextHandlerBuilder) -> Self {
        Self::new(builder)
    }
}

impl WrapRequestContextHandler for RequestContextHandlerBuilder {
    fn wrap_rc(&mut self, object: *mut RcImpl<sys::_cef_request_context_handler_t, Self>) {
        self.object = object;
    }
}

impl Rc for RequestContextHandlerBuilder {
    fn as_base(&self) -> &sys::cef_base_ref_counted_t {
        unsafe {
            let base = &*self.object;
            mem::transmute(&base.cef_object)
        }
    }
}

impl Clone for RequestContextHandlerBuilder {
    fn clone(&self) -> Self {
        let object = unsafe {
            let rc_impl = &mut *self.object;
            rc_impl.interface.add_ref();
            rc_impl
        };
        Self { object }
    }
}

impl ImplRequestContextHandler for RequestContextHandlerBuilder {
    #[inline]
    fn get_raw(&self) -> *mut sys::_cef_request_context_handler_t {
        self.object.cast()
    }
}
