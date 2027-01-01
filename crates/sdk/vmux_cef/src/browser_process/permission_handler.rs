use cef::sys::{cef_media_access_permission_types_t, cef_permission_request_types_t};
use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::mem;
use std::os::raw::c_int;
use std::ptr;
use std::rc::Rc as StdRc;
#[cfg(test)]
use std::sync::Arc;
#[cfg(test)]
use std::sync::atomic::AtomicI8;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use bevy_ecs::prelude::Entity;
use cef::rc::{Rc, RcImpl};
use cef::{
    Browser, CefString, Frame, ImplMediaAccessCallback, ImplPermissionHandler,
    ImplPermissionPromptCallback, MediaAccessCallback, PermissionPromptCallback,
    PermissionRequestResult, WrapPermissionHandler, sys,
};
use vmux_ecs::channel::ChannelSender;
use vmux_time::ClockHandle;

use crate::browser_process::renderer_handler::TextureWake;

#[derive(Clone, Debug)]
pub struct MediaPermissionRequest {
    pub webview: Entity,
    pub request_id: u64,
    pub origin: String,
    pub wants_camera: bool,
    pub wants_microphone: bool,
    pub wants_screen: bool,
}

pub type MediaPermissionSenderInner = ChannelSender<MediaPermissionRequest>;

const PROMPT_CAMERA_PAN_TILT_ZOOM: u32 =
    cef_permission_request_types_t::CEF_PERMISSION_TYPE_CAMERA_PAN_TILT_ZOOM as u32;
const PROMPT_CAMERA_STREAM: u32 =
    cef_permission_request_types_t::CEF_PERMISSION_TYPE_CAMERA_STREAM as u32;
const PROMPT_MIC_STREAM: u32 =
    cef_permission_request_types_t::CEF_PERMISSION_TYPE_MIC_STREAM as u32;
const MEDIA_DEVICE_AUDIO: u32 =
    cef_media_access_permission_types_t::CEF_MEDIA_PERMISSION_DEVICE_AUDIO_CAPTURE as u32;
const MEDIA_DEVICE_VIDEO: u32 =
    cef_media_access_permission_types_t::CEF_MEDIA_PERMISSION_DEVICE_VIDEO_CAPTURE as u32;
const MEDIA_DESKTOP_AUDIO: u32 =
    cef_media_access_permission_types_t::CEF_MEDIA_PERMISSION_DESKTOP_AUDIO_CAPTURE as u32;
const MEDIA_DESKTOP_VIDEO: u32 =
    cef_media_access_permission_types_t::CEF_MEDIA_PERMISSION_DESKTOP_VIDEO_CAPTURE as u32;
const HANDLED_PROMPT_MASK: u32 =
    PROMPT_CAMERA_PAN_TILT_ZOOM | PROMPT_CAMERA_STREAM | PROMPT_MIC_STREAM;
const HANDLED_MEDIA_MASK: u32 =
    MEDIA_DEVICE_AUDIO | MEDIA_DEVICE_VIDEO | MEDIA_DESKTOP_AUDIO | MEDIA_DESKTOP_VIDEO;
const MAX_PENDING_PERMISSIONS: usize = 64;
const PENDING_PERMISSION_TTL: Duration = Duration::from_secs(120);

static NEXT_REQUEST_ID: AtomicU64 = AtomicU64::new(1);

enum PendingCallback {
    Prompt(PermissionPromptCallback),
    Media {
        callback: MediaAccessCallback,
        granted_mask: u32,
    },
    #[cfg(test)]
    Probe(Arc<AtomicI8>),
    #[cfg(test)]
    Hook(Box<dyn FnOnce(bool)>),
}

struct ResolvedCallback;

impl From<(PendingCallback, bool)> for ResolvedCallback {
    fn from((callback, allow): (PendingCallback, bool)) -> Self {
        match callback {
            PendingCallback::Prompt(callback) => {
                callback.cont(if allow {
                    PermissionRequestResult::ACCEPT
                } else {
                    PermissionRequestResult::DENY
                });
            }
            PendingCallback::Media {
                callback,
                granted_mask,
            } => {
                callback.cont(if allow { granted_mask } else { 0 });
            }
            #[cfg(test)]
            PendingCallback::Probe(slot) => {
                slot.store(if allow { 1 } else { -1 }, Ordering::Release);
            }
            #[cfg(test)]
            PendingCallback::Hook(hook) => {
                hook(allow);
            }
        }
        Self
    }
}

struct PendingPermissionEntry {
    webview: Entity,
    created_at: Instant,
    callback: PendingCallback,
}

#[derive(Default)]
struct PendingPermissionRegistry {
    entries: HashMap<u64, PendingPermissionEntry>,
    order: VecDeque<u64>,
}

struct DeniedCallbacks(Vec<PendingCallback>);

impl From<(&mut PendingPermissionRegistry, Instant)> for DeniedCallbacks {
    fn from((registry, now): (&mut PendingPermissionRegistry, Instant)) -> Self {
        let mut expired = Vec::new();
        for (&request_id, entry) in &registry.entries {
            if now.saturating_duration_since(entry.created_at) >= PENDING_PERMISSION_TTL {
                expired.push(request_id);
            }
        }
        let mut denied = Vec::with_capacity(expired.len());
        for request_id in &expired {
            if let Some(entry) = registry.entries.remove(request_id) {
                denied.push(entry.callback);
            }
        }
        if !expired.is_empty() {
            registry
                .order
                .retain(|id| registry.entries.contains_key(id));
        }
        Self(denied)
    }
}

impl
    From<(
        &mut PendingPermissionRegistry,
        u64,
        Entity,
        Instant,
        PendingCallback,
    )> for DeniedCallbacks
{
    fn from(
        (registry, request_id, webview, now, callback): (
            &mut PendingPermissionRegistry,
            u64,
            Entity,
            Instant,
            PendingCallback,
        ),
    ) -> Self {
        let mut denied = Self::from((&mut *registry, now)).0;
        while registry.entries.len() >= MAX_PENDING_PERMISSIONS {
            let Some(oldest) = registry.order.pop_front() else {
                break;
            };
            if let Some(evicted) = registry.entries.remove(&oldest) {
                denied.push(evicted.callback);
            }
        }
        registry.entries.insert(
            request_id,
            PendingPermissionEntry {
                webview,
                created_at: now,
                callback,
            },
        );
        registry.order.push_back(request_id);
        Self(denied)
    }
}

#[derive(Clone, Default)]
pub struct PendingMediaPermissions(StdRc<RefCell<PendingPermissionRegistry>>);

fn resolve_denied(callbacks: Vec<PendingCallback>) {
    for callback in callbacks {
        let _ = ResolvedCallback::from((callback, false));
    }
}

pub fn resolve_media_permission_in(
    permissions: &PendingMediaPermissions,
    request_id: u64,
    allow: bool,
) {
    let now = Instant::from(&ClockHandle::default());
    let callbacks = {
        let mut registry = permissions.0.borrow_mut();
        let mut to_resolve: Vec<(PendingCallback, bool)> =
            DeniedCallbacks::from((&mut *registry, now))
                .0
                .into_iter()
                .map(|callback| (callback, false))
                .collect();
        if let Some(entry) = registry.entries.remove(&request_id) {
            registry.order.retain(|id| *id != request_id);
            to_resolve.push((entry.callback, allow));
        }
        to_resolve
    };
    for (callback, decision) in callbacks {
        let _ = ResolvedCallback::from((callback, decision));
    }
}

pub fn revoke_webview_permissions_in(permissions: &PendingMediaPermissions, webview: Entity) {
    let denied = {
        let mut registry = permissions.0.borrow_mut();
        let PendingPermissionRegistry { entries, order } = &mut *registry;
        let mut removed = Vec::new();
        for (&request_id, entry) in entries.iter() {
            if entry.webview == webview {
                removed.push(request_id);
            }
        }
        let mut denied = Vec::with_capacity(removed.len());
        for request_id in &removed {
            if let Some(entry) = entries.remove(request_id) {
                denied.push(entry.callback);
            }
        }
        if !removed.is_empty() {
            order.retain(|id| entries.contains_key(id));
        }
        denied
    };
    resolve_denied(denied);
}

pub fn revoke_all_permissions_in(permissions: &PendingMediaPermissions) {
    let denied = {
        let mut registry = permissions.0.borrow_mut();
        let denied = registry
            .entries
            .drain()
            .map(|(_, entry)| entry.callback)
            .collect();
        registry.order.clear();
        denied
    };
    resolve_denied(denied);
}

pub fn expire_pending_permissions_in(permissions: &PendingMediaPermissions) {
    let now = Instant::from(&ClockHandle::default());
    let denied = DeniedCallbacks::from((&mut *permissions.0.borrow_mut(), now)).0;
    resolve_denied(denied);
}

pub struct PermissionHandlerBuilder {
    object: *mut RcImpl<sys::cef_permission_handler_t, Self>,
    webview: Entity,
    sender: MediaPermissionSenderInner,
    permissions: PendingMediaPermissions,
    wake: Option<TextureWake>,
}

impl
    From<(
        Entity,
        MediaPermissionSenderInner,
        PendingMediaPermissions,
        Option<TextureWake>,
    )> for PermissionHandlerBuilder
{
    fn from(
        (webview, sender, permissions, wake): (
            Entity,
            MediaPermissionSenderInner,
            PendingMediaPermissions,
            Option<TextureWake>,
        ),
    ) -> Self {
        Self {
            object: ptr::null_mut(),
            webview,
            sender,
            permissions,
            wake,
        }
    }
}

impl Rc for PermissionHandlerBuilder {
    fn as_base(&self) -> &sys::cef_base_ref_counted_t {
        unsafe {
            let base = &*self.object;
            mem::transmute(&base.cef_object)
        }
    }
}

impl Clone for PermissionHandlerBuilder {
    fn clone(&self) -> Self {
        let object = unsafe {
            let rc_impl = &mut *self.object;
            rc_impl.interface.add_ref();
            rc_impl
        };
        Self {
            object,
            webview: self.webview,
            sender: self.sender.clone(),
            permissions: self.permissions.clone(),
            wake: self.wake.clone(),
        }
    }
}

impl WrapPermissionHandler for PermissionHandlerBuilder {
    fn wrap_rc(&mut self, object: *mut RcImpl<sys::cef_permission_handler_t, Self>) {
        self.object = object;
    }
}

impl ImplPermissionHandler for PermissionHandlerBuilder {
    fn on_show_permission_prompt(
        &self,
        _browser: Option<&mut Browser>,
        _prompt_id: u64,
        requesting_origin: Option<&CefString>,
        requested_permissions: u32,
        callback: Option<&mut PermissionPromptCallback>,
    ) -> c_int {
        let Some(callback) = callback else {
            return 0;
        };
        if requested_permissions == 0 || requested_permissions & !HANDLED_PROMPT_MASK != 0 {
            return 0;
        }
        let wants_camera =
            requested_permissions & (PROMPT_CAMERA_STREAM | PROMPT_CAMERA_PAN_TILT_ZOOM) != 0;
        let wants_microphone = requested_permissions & PROMPT_MIC_STREAM != 0;
        let Some(origin) = requesting_origin
            .map(|origin| origin.to_string())
            .filter(|origin| !origin.is_empty())
        else {
            callback.cont(PermissionRequestResult::DENY);
            return 1;
        };
        let request_id = NEXT_REQUEST_ID.fetch_add(1, Ordering::Relaxed);
        let now = Instant::from(&ClockHandle::default());
        let denied = DeniedCallbacks::from((
            &mut *self.permissions.0.borrow_mut(),
            request_id,
            self.webview,
            now,
            PendingCallback::Prompt(callback.clone()),
        ))
        .0;
        resolve_denied(denied);
        let sent = self
            .sender
            .send(MediaPermissionRequest {
                webview: self.webview,
                request_id,
                origin,
                wants_camera,
                wants_microphone,
                wants_screen: false,
            })
            .is_ok();
        if sent {
            if let Some(wake) = &self.wake {
                wake();
            }
        } else {
            resolve_media_permission_in(&self.permissions, request_id, false);
        }
        1
    }

    fn on_request_media_access_permission(
        &self,
        _browser: Option<&mut Browser>,
        _frame: Option<&mut Frame>,
        requesting_origin: Option<&CefString>,
        requested_permissions: u32,
        callback: Option<&mut MediaAccessCallback>,
    ) -> c_int {
        let Some(callback) = callback else {
            return 0;
        };
        let granted_mask = requested_permissions & HANDLED_MEDIA_MASK;
        if granted_mask == 0 {
            return 0;
        }
        let wants_camera = granted_mask & MEDIA_DEVICE_VIDEO != 0;
        let wants_microphone = granted_mask & MEDIA_DEVICE_AUDIO != 0;
        let wants_screen = granted_mask & (MEDIA_DESKTOP_AUDIO | MEDIA_DESKTOP_VIDEO) != 0;
        let Some(origin) = requesting_origin
            .map(|origin| origin.to_string())
            .filter(|origin| !origin.is_empty())
        else {
            callback.cont(0);
            return 1;
        };
        let request_id = NEXT_REQUEST_ID.fetch_add(1, Ordering::Relaxed);
        let now = Instant::from(&ClockHandle::default());
        let denied = DeniedCallbacks::from((
            &mut *self.permissions.0.borrow_mut(),
            request_id,
            self.webview,
            now,
            PendingCallback::Media {
                callback: callback.clone(),
                granted_mask,
            },
        ))
        .0;
        resolve_denied(denied);
        let sent = self
            .sender
            .send(MediaPermissionRequest {
                webview: self.webview,
                request_id,
                origin,
                wants_camera,
                wants_microphone,
                wants_screen,
            })
            .is_ok();
        if sent {
            if let Some(wake) = &self.wake {
                wake();
            }
        } else {
            resolve_media_permission_in(&self.permissions, request_id, false);
        }
        1
    }

    #[inline]
    fn get_raw(&self) -> *mut sys::cef_permission_handler_t {
        self.object.cast()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn revoking_a_webview_denies_only_its_pending_permissions() {
        let permissions = PendingMediaPermissions::default();
        let owner_a = Entity::from_bits(1);
        let owner_b = Entity::from_bits(2);
        let probe_a = Arc::new(AtomicI8::new(0));
        let probe_b = Arc::new(AtomicI8::new(0));
        let now = Instant::from(&ClockHandle::default());

        let _ = DeniedCallbacks::from((
            &mut *permissions.0.borrow_mut(),
            1,
            owner_a,
            now,
            PendingCallback::Probe(Arc::clone(&probe_a)),
        ));
        let _ = DeniedCallbacks::from((
            &mut *permissions.0.borrow_mut(),
            2,
            owner_b,
            now,
            PendingCallback::Probe(Arc::clone(&probe_b)),
        ));
        revoke_webview_permissions_in(&permissions, owner_a);

        assert_eq!(probe_a.load(Ordering::Acquire), -1);
        assert_eq!(probe_b.load(Ordering::Acquire), 0);
    }

    #[test]
    fn resolving_drops_borrow_before_invoking_callback() {
        let permissions = PendingMediaPermissions::default();
        let nested = permissions.clone();
        let now = Instant::from(&ClockHandle::default());
        let second_probe = Arc::new(AtomicI8::new(0));
        let second_for_assert = Arc::clone(&second_probe);

        let _ = DeniedCallbacks::from((
            &mut *permissions.0.borrow_mut(),
            101,
            Entity::from_bits(1),
            now,
            PendingCallback::Hook(Box::new(move |allow| {
                assert!(allow);
                resolve_media_permission_in(&nested, 102, false);
            })),
        ));
        let _ = DeniedCallbacks::from((
            &mut *permissions.0.borrow_mut(),
            102,
            Entity::from_bits(2),
            now,
            PendingCallback::Probe(second_probe),
        ));

        resolve_media_permission_in(&permissions, 101, true);
        assert_eq!(second_for_assert.load(Ordering::Acquire), -1);
    }
}
