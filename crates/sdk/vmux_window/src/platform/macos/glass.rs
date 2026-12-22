use std::collections::HashMap;
use std::ptr::{self, NonNull};

use bevy_app::{App, Plugin, PreUpdate, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::schedule::ApplyDeferred;
use bevy_window::Window;
use bevy_winit::WINIT_WINDOWS;
use block2::RcBlock;
use objc2::{
    AnyThread, ClassType, MainThreadMarker, MainThreadOnly,
    rc::Retained,
    runtime::{AnyClass, AnyObject},
};
use objc2_app_kit::{
    NSAutoresizingMaskOptions, NSBackingStoreType, NSColor, NSGlassEffectView,
    NSGlassEffectViewStyle, NSImage, NSImageScaling, NSImageView, NSPanel, NSView,
    NSVisualEffectBlendingMode, NSVisualEffectMaterial, NSVisualEffectState, NSVisualEffectView,
    NSWindow, NSWindowCollectionBehavior, NSWindowDidMoveNotification,
    NSWindowDidResizeNotification, NSWindowOrderingMode, NSWindowStyleMask,
};
use objc2_foundation::{NSNotification, NSNotificationCenter, NSPoint, NSRect, NSSize, NSString};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use tracing::{info, warn};

#[derive(Default, Clone, Copy, Debug)]
pub struct MacosGlassPlugin;

#[vmux_ecs::system_set]
pub enum MacosGlassSet {
    Install,
    SyncState,
    Apply,
}

impl Plugin for MacosGlassPlugin {
    fn build(&self, app: &mut App) {
        app.init_non_send::<WindowGlassHandles>()
            .add_observer(on_toggle_fullscreen)
            .add_systems(
                PreUpdate,
                (install, ApplyDeferred, attach_backdrop)
                    .chain()
                    .in_set(MacosGlassSet::Install),
            )
            .add_systems(Update, sync_state.in_set(MacosGlassSet::SyncState))
            .add_systems(
                Update,
                (
                    apply_backdrop,
                    apply_surface_background,
                    (sync_surface_wallpaper, layout_surface_wallpaper).chain(),
                )
                    .in_set(MacosGlassSet::Apply),
            );
    }
}

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WindowGlassManaged;

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WindowGlassInstalled {
    pub has_glass: bool,
    pub has_backdrop: bool,
    pub native_fullscreen: bool,
}

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WindowBackdrop {
    pub visible: bool,
    pub shadowed: bool,
}

#[derive(Component, Clone, Debug, Default, PartialEq)]
pub struct WindowSurface {
    pub opaque_srgb: Option<[f32; 3]>,
    pub wallpaper: Option<String>,
}

#[derive(Event, Clone, Copy, Debug, PartialEq, Eq)]
pub struct ToggleNativeFullscreen(pub Entity);

#[derive(Component)]
struct PendingGlassBackdrop;

struct SurfaceWallpaper {
    path: String,
    image_view: Retained<NSView>,
    glass_view: Retained<NSView>,
}

impl Drop for SurfaceWallpaper {
    fn drop(&mut self) {
        if MainThreadMarker::new().is_some() {
            self.glass_view.removeFromSuperview();
            self.image_view.removeFromSuperview();
        }
    }
}

pub struct NativeWindowGlass {
    glass: Option<Retained<NSGlassEffectView>>,
    backdrop_window: Option<Retained<NSPanel>>,
    parent_window: Option<Retained<NSWindow>>,
    observers: Vec<Retained<AnyObject>>,
    wallpaper: Option<SurfaceWallpaper>,
}

#[derive(Default)]
pub struct WindowGlassHandles(pub HashMap<Entity, NativeWindowGlass>);

impl Drop for NativeWindowGlass {
    fn drop(&mut self) {
        self.wallpaper = None;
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

type UninstalledGlassWindows<'w, 's> = Query<
    'w,
    's,
    Entity,
    (
        With<Window>,
        With<WindowGlassManaged>,
        Without<WindowGlassInstalled>,
    ),
>;

type ChangedSurfaceWindows<'w, 's> = Query<
    'w,
    's,
    (Entity, &'static WindowSurface),
    (
        With<WindowGlassInstalled>,
        Or<(Changed<WindowSurface>, Added<WindowGlassInstalled>)>,
    ),
>;

fn install(
    mut handles: NonSendMut<WindowGlassHandles>,
    windows: UninstalledGlassWindows,
    mut commands: Commands,
) {
    if MainThreadMarker::new().is_none() {
        return;
    }
    let has_glass_class = AnyClass::get(c"NSGlassEffectView").is_some();
    for entity in &windows {
        let Some(ns_view) = WINIT_WINDOWS.with_borrow(|native| {
            let id = native.entity_to_winit.get(&entity)?;
            let wrapper = native.windows.get(id)?;
            match wrapper.window_handle().ok()?.as_raw() {
                RawWindowHandle::AppKit(handle) => Some(handle.ns_view.as_ptr()),
                _ => None,
            }
        }) else {
            continue;
        };
        let content: &NSView = unsafe { &*ns_view.cast::<NSView>() };
        let Some(parent_window) = content.window() else {
            continue;
        };
        let native_fullscreen = parent_window
            .styleMask()
            .contains(NSWindowStyleMask::FullScreen);
        handles.0.insert(
            entity,
            NativeWindowGlass {
                glass: None,
                backdrop_window: None,
                parent_window: Some(parent_window),
                observers: Vec::new(),
                wallpaper: None,
            },
        );
        if !has_glass_class {
            warn!("glass: NSGlassEffectView unavailable (needs macOS 26+)");
            commands.entity(entity).insert(WindowGlassInstalled {
                has_glass: false,
                has_backdrop: false,
                native_fullscreen,
            });
            continue;
        }
        commands.entity(entity).insert((
            WindowGlassInstalled {
                has_glass: true,
                has_backdrop: true,
                native_fullscreen,
            },
            PendingGlassBackdrop,
        ));
    }
}

fn attach_backdrop(
    mut handles: NonSendMut<WindowGlassHandles>,
    pending: Query<Entity, With<PendingGlassBackdrop>>,
    mut commands: Commands,
) {
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    for entity in &pending {
        commands.entity(entity).remove::<PendingGlassBackdrop>();
        let Some(native) = handles.0.get_mut(&entity) else {
            continue;
        };
        let Some(parent_window) = native.parent_window.clone() else {
            continue;
        };
        let frame = parent_window.frame();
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
        glass.setTintColor(Some(&clear_color));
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
        unsafe {
            parent_window.addChildWindow_ordered(backdrop, NSWindowOrderingMode::Below);
        }
        parent_window.setHasShadow(false);
        let follower = backdrop_window.clone();
        let tracked = parent_window.clone();
        let block = RcBlock::new(move |_n: NonNull<NSNotification>| {
            let follower: &NSWindow = follower.as_super();
            follower.setFrame_display(tracked.frame(), false);
        });
        let center = NSNotificationCenter::defaultCenter();
        for name in unsafe { [NSWindowDidResizeNotification, NSWindowDidMoveNotification] } {
            let token = unsafe {
                center.addObserverForName_object_queue_usingBlock(
                    Some(name),
                    Some(&parent_window),
                    None,
                    &block,
                )
            };
            let raw = Retained::into_raw(token) as *mut AnyObject;
            if let Some(observer) = unsafe { Retained::from_raw(raw) } {
                native.observers.push(observer);
            }
        }
        native.glass = Some(glass);
        native.backdrop_window = Some(backdrop_window);
        info!(
            ?entity,
            "glass: NSGlassEffectView installed in nonactivating child-window backdrop"
        );
    }
}

fn sync_state(
    mut handles: NonSendMut<WindowGlassHandles>,
    mut installed: Query<(Entity, &mut WindowGlassInstalled), With<Window>>,
) {
    handles.0.retain(|entity, _| installed.contains(*entity));
    for (entity, mut state) in &mut installed {
        let Some(native) = handles.0.get(&entity) else {
            continue;
        };
        let fullscreen = native
            .parent_window
            .as_ref()
            .is_some_and(|window| window.styleMask().contains(NSWindowStyleMask::FullScreen));
        if state.native_fullscreen != fullscreen {
            state.native_fullscreen = fullscreen;
        }
    }
}

fn on_toggle_fullscreen(trigger: On<ToggleNativeFullscreen>, handles: NonSend<WindowGlassHandles>) {
    if let Some(native) = handles.0.get(&trigger.event().0)
        && let Some(parent_window) = &native.parent_window
    {
        parent_window.toggleFullScreen(None);
    }
}

fn apply_backdrop(
    handles: NonSend<WindowGlassHandles>,
    windows: Query<(Entity, Ref<WindowBackdrop>), With<WindowGlassInstalled>>,
) {
    for (entity, backdrop) in &windows {
        let Some(native) = handles.0.get(&entity) else {
            continue;
        };
        if let (Some(backdrop_window), Some(parent_window)) =
            (&native.backdrop_window, &native.parent_window)
        {
            let window: &NSWindow = backdrop_window.as_super();
            window.setFrame_display(parent_window.frame(), false);
            if backdrop.is_changed() {
                window.setHasShadow(backdrop.shadowed);
                window.invalidateShadow();
            }
        }
        if backdrop.is_changed()
            && let Some(effect) = &native.glass
        {
            let glass_view: &NSView = effect;
            glass_view.setHidden(!backdrop.visible);
        }
    }
}

fn apply_surface_background(handles: NonSend<WindowGlassHandles>, windows: ChangedSurfaceWindows) {
    if MainThreadMarker::new().is_none() {
        return;
    }
    for (entity, surface) in &windows {
        let Some(window) = handles
            .0
            .get(&entity)
            .and_then(|native| native.parent_window.as_ref())
        else {
            continue;
        };
        let Some(content) = window.contentView() else {
            continue;
        };
        content.setWantsLayer(true);
        let Some(layer) = content.layer() else {
            continue;
        };
        let opaque = surface.opaque_srgb.is_some();
        let color = match surface.opaque_srgb {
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
        window.setOpaque(opaque);
        window.setBackgroundColor(Some(&color));
    }
}

fn sync_surface_wallpaper(
    mut handles: NonSendMut<WindowGlassHandles>,
    windows: Query<(Entity, &WindowSurface), With<WindowGlassInstalled>>,
) {
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    for (entity, surface) in &windows {
        let Some(native) = handles.0.get_mut(&entity) else {
            continue;
        };
        let Some(path) = surface.wallpaper.as_deref() else {
            native.wallpaper = None;
            continue;
        };
        if native
            .wallpaper
            .as_ref()
            .is_some_and(|current| current.path == path)
        {
            continue;
        }
        let Some(content) = native
            .parent_window
            .as_ref()
            .and_then(|window| window.contentView())
        else {
            continue;
        };
        let Some(image) =
            NSImage::initWithContentsOfFile(NSImage::alloc(), &NSString::from_str(path))
        else {
            continue;
        };
        native.wallpaper = None;
        let bounds = content.bounds();
        let resize = NSAutoresizingMaskOptions::ViewWidthSizable
            | NSAutoresizingMaskOptions::ViewHeightSizable;
        let img = NSImageView::initWithFrame(NSImageView::alloc(mtm), bounds);
        img.setImage(Some(&image));
        img.setImageScaling(NSImageScaling::ScaleAxesIndependently);
        img.setAutoresizingMask(resize);
        let image_view: Retained<NSView> = Retained::into_super(Retained::into_super(img));
        let glass_view: Retained<NSView> = if AnyClass::get(c"NSGlassEffectView").is_some() {
            let glass = NSGlassEffectView::new(mtm);
            glass.setStyle(NSGlassEffectViewStyle::Clear);
            glass.setTintColor(Some(&NSColor::clearColor()));
            glass.setCornerRadius(0.0);
            Retained::into_super(glass)
        } else {
            let blur = NSVisualEffectView::initWithFrame(NSVisualEffectView::alloc(mtm), bounds);
            blur.setMaterial(NSVisualEffectMaterial::UnderWindowBackground);
            blur.setBlendingMode(NSVisualEffectBlendingMode::WithinWindow);
            blur.setState(NSVisualEffectState::Active);
            Retained::into_super(blur)
        };
        glass_view.setFrame(bounds);
        glass_view.setAutoresizingMask(resize);
        native.wallpaper = Some(SurfaceWallpaper {
            path: path.to_string(),
            image_view,
            glass_view,
        });
    }
}

fn layout_surface_wallpaper(
    handles: NonSend<WindowGlassHandles>,
    windows: Query<Entity, With<WindowGlassInstalled>>,
) {
    if MainThreadMarker::new().is_none() {
        return;
    }
    for entity in &windows {
        let Some(native) = handles.0.get(&entity) else {
            continue;
        };
        let Some(wallpaper) = native.wallpaper.as_ref() else {
            continue;
        };
        let Some(content) = native
            .parent_window
            .as_ref()
            .and_then(|window| window.contentView())
        else {
            continue;
        };
        let bounds = content.bounds();
        if wallpaper.image_view.frame() != bounds {
            wallpaper.image_view.setFrame(bounds);
        }
        if wallpaper.glass_view.frame() != bounds {
            wallpaper.glass_view.setFrame(bounds);
        }
        let subviews = content.subviews();
        let bottom_ok = subviews.count() >= 2
            && ptr::eq(
                Retained::as_ptr(&subviews.objectAtIndex(0)),
                Retained::as_ptr(&wallpaper.image_view),
            )
            && ptr::eq(
                Retained::as_ptr(&subviews.objectAtIndex(1)),
                Retained::as_ptr(&wallpaper.glass_view),
            );
        if !bottom_ok {
            content.addSubview_positioned_relativeTo(
                &wallpaper.image_view,
                NSWindowOrderingMode::Below,
                None,
            );
            content.addSubview_positioned_relativeTo(
                &wallpaper.glass_view,
                NSWindowOrderingMode::Above,
                Some(&wallpaper.image_view),
            );
        }
    }
}
