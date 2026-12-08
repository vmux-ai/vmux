use std::cell::RefCell;
use std::collections::HashMap;
use std::ptr::NonNull;

use bevy_ecs::prelude::Entity;
use bevy_winit::WINIT_WINDOWS;
use objc2::{
    AnyThread, ClassType, MainThreadMarker, MainThreadOnly,
    rc::Retained,
    runtime::{AnyClass, AnyObject},
};
use objc2_app_kit::{
    NSAutoresizingMaskOptions, NSBackingStoreType, NSColor, NSGlassEffectView,
    NSGlassEffectViewStyle, NSImage, NSImageScaling, NSImageView, NSPanel, NSView, NSWindow,
    NSWindowCollectionBehavior, NSWindowDidMoveNotification, NSWindowDidResizeNotification,
    NSWindowOrderingMode, NSWindowStyleMask,
};
use objc2_foundation::{NSNotification, NSNotificationCenter, NSPoint, NSRect, NSSize, NSString};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use tracing::{info, warn};

#[derive(Default)]
pub struct WindowGlassHandles(pub HashMap<Entity, NativeWindowGlass>);

const WALLPAPER_VIEW_TAG: isize = 0x564D_5750;

thread_local! {
    static WALLPAPER_PATHS: RefCell<HashMap<Entity, String>> = RefCell::new(HashMap::new());
}

pub struct NativeWindowGlass {
    glass: Option<Retained<NSGlassEffectView>>,
    backdrop_window: Option<Retained<NSPanel>>,
    parent_window: Option<Retained<NSWindow>>,
    observers: Vec<Retained<AnyObject>>,
}

impl NativeWindowGlass {
    pub fn install(entity: Entity) -> Option<Self> {
        let mtm = MainThreadMarker::new()?;
        let ns_view = Self::content_view_ptr(entity)?;
        let content: &NSView = unsafe { &*ns_view.cast::<NSView>() };
        let parent_window = content.window()?;
        if AnyClass::get(c"NSGlassEffectView").is_none() {
            warn!("glass: NSGlassEffectView unavailable (needs macOS 26+)");
            return Some(Self {
                glass: None,
                backdrop_window: None,
                parent_window: Some(parent_window),
                observers: Vec::new(),
            });
        }
        let (backdrop_window, glass) = Self::build_backdrop(mtm, parent_window.frame());
        let backdrop: &NSWindow = backdrop_window.as_super();
        unsafe {
            parent_window.addChildWindow_ordered(backdrop, NSWindowOrderingMode::Below);
        }
        parent_window.setHasShadow(false);
        let observers = Self::attach_observers(&backdrop_window, &parent_window);
        let native = Self {
            glass: Some(glass),
            backdrop_window: Some(backdrop_window),
            parent_window: Some(parent_window),
            observers,
        };
        info!(
            ?entity,
            "glass: NSGlassEffectView installed in nonactivating child-window backdrop"
        );
        Some(native)
    }

    pub fn is_installed(&self) -> bool {
        self.glass.is_some()
    }

    pub fn has_backdrop(&self) -> bool {
        self.backdrop_window.is_some() && self.parent_window.is_some()
    }

    pub fn is_fullscreen(&self) -> bool {
        self.parent_window
            .as_ref()
            .is_some_and(|window| window.styleMask().contains(NSWindowStyleMask::FullScreen))
    }

    pub fn toggle_fullscreen(&self) {
        if let Some(parent_window) = &self.parent_window {
            parent_window.toggleFullScreen(None);
        }
    }

    pub fn sync_backdrop_frame(&self) {
        if let (Some(backdrop_window), Some(parent_window)) =
            (&self.backdrop_window, &self.parent_window)
        {
            let backdrop: &NSWindow = backdrop_window.as_super();
            backdrop.setFrame_display(parent_window.frame(), false);
        }
    }

    pub fn set_backdrop_shadow(&self, shadowed: bool) {
        if let Some(backdrop_window) = &self.backdrop_window {
            let backdrop: &NSWindow = backdrop_window.as_super();
            backdrop.setHasShadow(shadowed);
            backdrop.invalidateShadow();
        }
    }

    pub fn set_glass_visible(&self, visible: bool) {
        if let Some(effect) = &self.glass {
            let glass_view: &NSView = effect;
            glass_view.setHidden(!visible);
        }
    }

    pub fn apply_surface_background(entity: Entity, opaque_srgb: Option<[f32; 3]>) {
        if MainThreadMarker::new().is_none() {
            return;
        }
        let Some(ns_view) = Self::content_view_ptr(entity) else {
            return;
        };
        let content: &NSView = unsafe { &*ns_view.cast::<NSView>() };
        content.setWantsLayer(true);
        let Some(layer) = content.layer() else {
            return;
        };
        let opaque = opaque_srgb.is_some();
        let color = match opaque_srgb {
            Some([red, green, blue]) => NSColor::colorWithSRGBRed_green_blue_alpha(
                red.into(),
                green.into(),
                blue.into(),
                1.0,
            ),
            None => NSColor::clearColor(),
        };
        layer.setOpaque(opaque);
        layer.setBackgroundColor(Some(&color.CGColor()));
        if let Some(window) = content.window() {
            window.setOpaque(opaque);
            window.setBackgroundColor(Some(&color));
        }
    }

    pub fn sync_surface_wallpaper(entity: Entity, path: Option<&str>) {
        let Some(mtm) = MainThreadMarker::new() else {
            return;
        };
        let Some(ns_view) = Self::content_view_ptr(entity) else {
            return;
        };
        let content: &NSView = unsafe { &*ns_view.cast::<NSView>() };
        let existing = content
            .subviews()
            .into_iter()
            .find(|view| view.tag() == WALLPAPER_VIEW_TAG);
        let Some(path) = path else {
            WALLPAPER_PATHS.with_borrow_mut(|paths| {
                paths.remove(&entity);
            });
            if let Some(view) = existing {
                view.removeFromSuperview();
            }
            return;
        };
        let same_path = WALLPAPER_PATHS
            .with_borrow(|paths| paths.get(&entity).is_some_and(|current| current == path));
        let view = match existing {
            Some(view) if same_path => view,
            existing => {
                let ns_path = NSString::from_str(path);
                let Some(image) = NSImage::initWithContentsOfFile(NSImage::alloc(), &ns_path)
                else {
                    return;
                };
                if let Some(previous) = existing {
                    previous.removeFromSuperview();
                }
                let image_view =
                    NSImageView::initWithFrame(NSImageView::alloc(mtm), content.bounds());
                image_view.setTag(WALLPAPER_VIEW_TAG);
                image_view.setImage(Some(&image));
                image_view.setImageScaling(NSImageScaling::ScaleAxesIndependently);
                image_view.setAutoresizingMask(
                    NSAutoresizingMaskOptions::ViewWidthSizable
                        | NSAutoresizingMaskOptions::ViewHeightSizable,
                );
                content.addSubview_positioned_relativeTo(
                    &image_view,
                    NSWindowOrderingMode::Below,
                    None,
                );
                WALLPAPER_PATHS.with_borrow_mut(|paths| {
                    paths.insert(entity, path.to_string());
                });
                Retained::into_super(Retained::into_super(image_view))
            }
        };
        let bounds = content.bounds();
        if view.frame() != bounds {
            view.setFrame(bounds);
        }
        let already_bottom = content
            .subviews()
            .firstObject()
            .is_some_and(|first| std::ptr::eq(Retained::as_ptr(&first), Retained::as_ptr(&view)));
        if !already_bottom {
            content.addSubview_positioned_relativeTo(&view, NSWindowOrderingMode::Below, None);
        }
    }

    fn build_backdrop(
        mtm: MainThreadMarker,
        frame: NSRect,
    ) -> (Retained<NSPanel>, Retained<NSGlassEffectView>) {
        let backdrop_window = NSPanel::initWithContentRect_styleMask_backing_defer(
            NSPanel::alloc(mtm),
            frame,
            NSWindowStyleMask::Borderless | NSWindowStyleMask::NonactivatingPanel,
            NSBackingStoreType::Buffered,
            false,
        );
        let clear_color = NSColor::clearColor();
        let backdrop: &NSWindow = backdrop_window.as_super();
        unsafe { backdrop.setReleasedWhenClosed(false) };
        backdrop.setOpaque(false);
        backdrop.setBackgroundColor(Some(&clear_color));
        backdrop.setHasShadow(false);
        backdrop.setIgnoresMouseEvents(true);
        backdrop.setCanHide(false);
        backdrop.setHidesOnDeactivate(false);
        backdrop_window.setFloatingPanel(false);
        backdrop_window.setBecomesKeyOnlyIfNeeded(true);
        backdrop.setCollectionBehavior(
            NSWindowCollectionBehavior::FullScreenAuxiliary
                | NSWindowCollectionBehavior::IgnoresCycle,
        );
        let glass: Retained<NSGlassEffectView> = NSGlassEffectView::new(mtm);
        glass.setStyle(NSGlassEffectViewStyle::Clear);
        glass.setTintColor(Some(&NSColor::clearColor()));
        let glass_view: &NSView = &glass;
        glass_view.setFrame(NSRect::new(
            NSPoint::new(0.0, 0.0),
            NSSize::new(frame.size.width, frame.size.height),
        ));
        glass_view.setAutoresizingMask(
            NSAutoresizingMaskOptions::ViewWidthSizable
                | NSAutoresizingMaskOptions::ViewHeightSizable,
        );
        backdrop.setContentView(Some(glass_view));
        (backdrop_window, glass)
    }

    fn attach_observers(
        backdrop: &Retained<NSPanel>,
        parent: &Retained<NSWindow>,
    ) -> Vec<Retained<AnyObject>> {
        let mut observers = Vec::new();
        let follower = backdrop.clone();
        let tracked = parent.clone();
        let block = block2::RcBlock::new(move |_n: NonNull<NSNotification>| {
            let follower: &NSWindow = follower.as_super();
            follower.setFrame_display(tracked.frame(), false);
        });
        let center = NSNotificationCenter::defaultCenter();
        let names = unsafe { [NSWindowDidResizeNotification, NSWindowDidMoveNotification] };
        for name in names {
            let token = unsafe {
                center.addObserverForName_object_queue_usingBlock(
                    Some(name),
                    Some(parent),
                    None,
                    &block,
                )
            };
            let raw = Retained::into_raw(token) as *mut AnyObject;
            if let Some(observer) = unsafe { Retained::from_raw(raw) } {
                observers.push(observer);
            }
        }
        observers
    }

    fn content_view_ptr(entity: Entity) -> Option<*mut core::ffi::c_void> {
        WINIT_WINDOWS.with_borrow(|windows| {
            let id = windows.entity_to_winit.get(&entity)?;
            let wrapper = windows.windows.get(id)?;
            let handle = wrapper.window_handle().ok()?;
            match handle.as_raw() {
                RawWindowHandle::AppKit(h) => Some(h.ns_view.as_ptr()),
                _ => None,
            }
        })
    }
}

impl Drop for NativeWindowGlass {
    fn drop(&mut self) {
        if !self.observers.is_empty() {
            let center = NSNotificationCenter::defaultCenter();
            for token in self.observers.drain(..) {
                unsafe {
                    center.removeObserver(&token);
                }
            }
        }
        if MainThreadMarker::new().is_some()
            && let Some(backdrop_window) = self.backdrop_window.take()
        {
            let backdrop: &NSWindow = backdrop_window.as_super();
            if let Some(parent_window) = self.parent_window.as_ref() {
                parent_window.removeChildWindow(backdrop);
            }
            backdrop.orderOut(None);
            backdrop.close();
        }
    }
}
