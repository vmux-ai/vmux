use bevy_app::{App, Last, Plugin, PostStartup};
use bevy_ecs::prelude::*;
use objc2::{ClassType, MainThreadMarker, MainThreadOnly, rc::Retained, runtime::AnyClass};
use objc2_app_kit::{
    NSAnimatablePropertyContainer, NSAutoresizingMaskOptions, NSBackingStoreType, NSColor, NSFont,
    NSGlassEffectView, NSGlassEffectViewStyle, NSPanel, NSProgressIndicator,
    NSProgressIndicatorStyle, NSScreen, NSTextAlignment, NSTextField, NSView,
    NSVisualEffectBlendingMode, NSVisualEffectMaterial, NSVisualEffectState, NSVisualEffectView,
    NSWindow, NSWindowCollectionBehavior, NSWindowStyleMask,
};
use objc2_foundation::{NSPoint, NSRect, NSSize, NSString};

const SPLASH_WIDTH: f64 = 280.0;
const SPLASH_HEIGHT: f64 = 280.0;
const SPLASH_TITLE_HEIGHT: f64 = 40.0;
const SPLASH_SPINNER_SIZE: f64 = 32.0;
const SPLASH_STATUS_HEIGHT: f64 = 20.0;

#[derive(Default, Clone, Copy, Debug)]
pub struct MacosSplashPlugin;

#[vmux_ecs::system_set]
pub enum MacosSplashSet {
    Sync,
}

impl Plugin for MacosSplashPlugin {
    fn build(&self, app: &mut App) {
        app.init_non_send::<SplashPanelHandle>()
            .add_systems(
                PostStartup,
                (create_panel, populate_panel)
                    .chain()
                    .in_set(MacosSplashSet::Sync),
            )
            .add_systems(
                Last,
                (create_panel, populate_panel, sync)
                    .chain()
                    .in_set(MacosSplashSet::Sync),
            );
    }
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct SplashPanel {
    pub title: String,
    pub status: String,
    pub dismissing: bool,
}

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SplashPanelActive;

pub struct NativeSplashPanel {
    window: Option<Retained<NSPanel>>,
    container: Option<Retained<NSView>>,
    status_label: Option<Retained<NSTextField>>,
    fading: bool,
}

#[derive(Default)]
pub struct SplashPanelHandle {
    pub panel: Option<NativeSplashPanel>,
    pub owner: Option<Entity>,
}

impl Drop for NativeSplashPanel {
    fn drop(&mut self) {
        if let Some(panel) = self.window.take() {
            let window: &NSWindow = panel.as_super();
            window.close();
        }
        self.container = None;
        self.status_label = None;
    }
}

fn create_panel(
    mut state: NonSendMut<SplashPanelHandle>,
    panels: Query<(Entity, &SplashPanel), Without<SplashPanelActive>>,
) {
    if state.panel.is_some() {
        return;
    }
    let Some((owner, _)) = panels.iter().find(|(_, splash)| !splash.dismissing) else {
        return;
    };
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let Some(screen) = NSScreen::mainScreen(mtm) else {
        return;
    };
    let vf = screen.visibleFrame();
    let frame = NSRect::new(
        NSPoint::new(
            vf.origin.x + (vf.size.width - SPLASH_WIDTH) / 2.0,
            vf.origin.y + (vf.size.height - SPLASH_HEIGHT) / 2.0,
        ),
        NSSize::new(SPLASH_WIDTH, SPLASH_HEIGHT),
    );
    let panel = NSPanel::initWithContentRect_styleMask_backing_defer(
        NSPanel::alloc(mtm),
        frame,
        NSWindowStyleMask::Borderless | NSWindowStyleMask::NonactivatingPanel,
        NSBackingStoreType::Buffered,
        false,
    );
    let window: &NSWindow = panel.as_super();
    window.setOpaque(false);
    window.setBackgroundColor(Some(&NSColor::clearColor()));
    window.setHasShadow(true);
    unsafe { window.setReleasedWhenClosed(false) };
    panel.setBecomesKeyOnlyIfNeeded(true);
    window.setCollectionBehavior(
        NSWindowCollectionBehavior::CanJoinAllSpaces
            | NSWindowCollectionBehavior::FullScreenAuxiliary
            | NSWindowCollectionBehavior::IgnoresCycle,
    );
    let bounds = NSRect::new(
        NSPoint::new(0.0, 0.0),
        NSSize::new(SPLASH_WIDTH, SPLASH_HEIGHT),
    );
    let container = NSView::initWithFrame(NSView::alloc(mtm), bounds);
    container.setWantsLayer(true);
    if let Some(layer) = container.layer() {
        layer.setCornerRadius(20.0);
        layer.setMasksToBounds(true);
    }
    let resize =
        NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewHeightSizable;
    if AnyClass::get(c"NSGlassEffectView").is_some() {
        let glass = NSGlassEffectView::new(mtm);
        glass.setStyle(NSGlassEffectViewStyle::Clear);
        glass.setTintColor(Some(&NSColor::clearColor()));
        let view: &NSView = &glass;
        view.setFrame(bounds);
        view.setAutoresizingMask(resize);
        container.addSubview(view);
    } else {
        let blur = NSVisualEffectView::initWithFrame(NSVisualEffectView::alloc(mtm), bounds);
        blur.setMaterial(NSVisualEffectMaterial::HUDWindow);
        blur.setBlendingMode(NSVisualEffectBlendingMode::BehindWindow);
        blur.setState(NSVisualEffectState::Active);
        let view: &NSView = &blur;
        view.setAutoresizingMask(resize);
        container.addSubview(view);
    }
    state.panel = Some(NativeSplashPanel {
        window: Some(panel),
        container: Some(container),
        status_label: None,
        fading: false,
    });
    state.owner = Some(owner);
}

fn populate_panel(
    mut state: NonSendMut<SplashPanelHandle>,
    panels: Query<&SplashPanel>,
    mut commands: Commands,
) {
    let Some(owner) = state.owner else {
        return;
    };
    let Some(panel) = state.panel.as_mut() else {
        return;
    };
    if panel.status_label.is_some() {
        return;
    }
    let (Some(mtm), Ok(splash), Some(container), Some(window_panel)) = (
        MainThreadMarker::new(),
        panels.get(owner),
        panel.container.take(),
        panel.window.as_ref(),
    ) else {
        return;
    };
    let title_label = NSTextField::labelWithString(&NSString::from_str(&splash.title), mtm);
    title_label.setFrame(NSRect::new(
        NSPoint::new(0.0, (SPLASH_HEIGHT - SPLASH_TITLE_HEIGHT) / 2.0 + 40.0),
        NSSize::new(SPLASH_WIDTH, SPLASH_TITLE_HEIGHT),
    ));
    title_label.setAlignment(NSTextAlignment::Center);
    title_label.setFont(Some(&NSFont::boldSystemFontOfSize(28.0)));
    title_label.setTextColor(Some(&NSColor::labelColor()));
    container.addSubview(&title_label);
    let spinner = NSProgressIndicator::initWithFrame(
        NSProgressIndicator::alloc(mtm),
        NSRect::new(
            NSPoint::new(
                (SPLASH_WIDTH - SPLASH_SPINNER_SIZE) / 2.0,
                (SPLASH_HEIGHT - SPLASH_SPINNER_SIZE) / 2.0 - 56.0,
            ),
            NSSize::new(SPLASH_SPINNER_SIZE, SPLASH_SPINNER_SIZE),
        ),
    );
    spinner.setStyle(NSProgressIndicatorStyle::Spinning);
    spinner.setIndeterminate(true);
    unsafe { spinner.startAnimation(None) };
    container.addSubview(&spinner);
    let status = NSTextField::labelWithString(&NSString::from_str(&splash.status), mtm);
    status.setFrame(NSRect::new(
        NSPoint::new(0.0, (SPLASH_HEIGHT - SPLASH_STATUS_HEIGHT) / 2.0 - 96.0),
        NSSize::new(SPLASH_WIDTH, SPLASH_STATUS_HEIGHT),
    ));
    status.setAlignment(NSTextAlignment::Center);
    status.setFont(Some(&NSFont::systemFontOfSize(12.0)));
    status.setTextColor(Some(&NSColor::secondaryLabelColor()));
    container.addSubview(&status);
    let window: &NSWindow = window_panel.as_super();
    window.setContentView(Some(&container));
    window.orderFrontRegardless();
    panel.status_label = Some(status);
    commands.entity(owner).insert(SplashPanelActive);
}

fn sync(
    mut state: NonSendMut<SplashPanelHandle>,
    panels: Query<Ref<SplashPanel>>,
    mut commands: Commands,
) {
    let Some(owner) = state.owner else {
        return;
    };
    let Ok(splash) = panels.get(owner) else {
        drop(state.panel.take());
        state.owner = None;
        commands.entity(owner).try_remove::<SplashPanelActive>();
        return;
    };
    if !splash.is_changed() {
        return;
    }
    let Some(panel) = state.panel.as_mut() else {
        return;
    };
    if let Some(label) = &panel.status_label {
        label.setStringValue(&NSString::from_str(&splash.status));
    }
    if splash.dismissing && !panel.fading {
        if let Some(window) = &panel.window {
            let window: &NSWindow = window.as_super();
            window.animator().setAlphaValue(0.0);
        }
        panel.fading = true;
    }
}
