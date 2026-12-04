use std::time::Instant;

use bevy_ecs::prelude::Entity;
use objc2::{ClassType, MainThreadMarker, MainThreadOnly, rc::Retained, runtime::AnyClass};
use objc2_app_kit::{
    NSAnimatablePropertyContainer, NSAutoresizingMaskOptions, NSBackingStoreType, NSColor, NSFont,
    NSGlassEffectView, NSGlassEffectViewStyle, NSPanel, NSProgressIndicator,
    NSProgressIndicatorStyle, NSScreen, NSTextAlignment, NSTextField, NSView,
    NSVisualEffectBlendingMode, NSVisualEffectMaterial, NSVisualEffectState, NSVisualEffectView,
    NSWindow, NSWindowCollectionBehavior, NSWindowStyleMask,
};
use objc2_foundation::{NSPoint, NSRect, NSSize, NSString};

#[derive(Default)]
pub struct SplashPanelHandle {
    pub panel: Option<NativeSplashPanel>,
    pub owner: Option<Entity>,
    pub fade_started: Option<Instant>,
}

pub struct NativeSplashPanel {
    window: Option<Retained<NSPanel>>,
    status_label: Option<Retained<NSTextField>>,
}

impl NativeSplashPanel {
    const WIDTH: f64 = 280.0;
    const HEIGHT: f64 = 280.0;
    const TITLE_HEIGHT: f64 = 40.0;
    const SPINNER_SIZE: f64 = 32.0;
    const STATUS_HEIGHT: f64 = 20.0;

    pub fn show(title: &str, initial_status: &str) -> Option<Self> {
        let mtm = MainThreadMarker::new()?;
        let screen = NSScreen::mainScreen(mtm)?;

        let vf = screen.visibleFrame();
        let frame = NSRect::new(
            NSPoint::new(
                vf.origin.x + (vf.size.width - Self::WIDTH) / 2.0,
                vf.origin.y + (vf.size.height - Self::HEIGHT) / 2.0,
            ),
            NSSize::new(Self::WIDTH, Self::HEIGHT),
        );

        let panel = Self::build_panel(mtm, frame);
        let window: &NSWindow = panel.as_super();

        let bounds = NSRect::new(
            NSPoint::new(0.0, 0.0),
            NSSize::new(Self::WIDTH, Self::HEIGHT),
        );
        let container = NSView::initWithFrame(NSView::alloc(mtm), bounds);
        container.setWantsLayer(true);
        if let Some(layer) = container.layer() {
            layer.setCornerRadius(20.0);
            layer.setMasksToBounds(true);
        }
        Self::attach_backdrop(mtm, &container, bounds);

        let title_label = NSTextField::labelWithString(&NSString::from_str(title), mtm);
        title_label.setFrame(NSRect::new(
            NSPoint::new(0.0, (Self::HEIGHT - Self::TITLE_HEIGHT) / 2.0 + 40.0),
            NSSize::new(Self::WIDTH, Self::TITLE_HEIGHT),
        ));
        title_label.setAlignment(NSTextAlignment::Center);
        title_label.setFont(Some(&NSFont::boldSystemFontOfSize(28.0)));
        title_label.setTextColor(Some(&NSColor::labelColor()));
        container.addSubview(&title_label);

        let spinner = NSProgressIndicator::initWithFrame(
            NSProgressIndicator::alloc(mtm),
            NSRect::new(
                NSPoint::new(
                    (Self::WIDTH - Self::SPINNER_SIZE) / 2.0,
                    (Self::HEIGHT - Self::SPINNER_SIZE) / 2.0 - 56.0,
                ),
                NSSize::new(Self::SPINNER_SIZE, Self::SPINNER_SIZE),
            ),
        );
        spinner.setStyle(NSProgressIndicatorStyle::Spinning);
        spinner.setIndeterminate(true);
        unsafe { spinner.startAnimation(None) };
        container.addSubview(&spinner);

        let status = NSTextField::labelWithString(&NSString::from_str(initial_status), mtm);
        status.setFrame(NSRect::new(
            NSPoint::new(0.0, (Self::HEIGHT - Self::STATUS_HEIGHT) / 2.0 - 96.0),
            NSSize::new(Self::WIDTH, Self::STATUS_HEIGHT),
        ));
        status.setAlignment(NSTextAlignment::Center);
        status.setFont(Some(&NSFont::systemFontOfSize(12.0)));
        status.setTextColor(Some(&NSColor::secondaryLabelColor()));
        container.addSubview(&status);

        window.setContentView(Some(&container));
        window.orderFrontRegardless();

        Some(Self {
            window: Some(panel),
            status_label: Some(status),
        })
    }

    pub fn update_status(&self, text: &str) {
        if let Some(label) = &self.status_label {
            label.setStringValue(&NSString::from_str(text));
        }
    }

    pub fn begin_fade_out(&self) {
        if let Some(panel) = &self.window {
            let window: &NSWindow = panel.as_super();
            window.animator().setAlphaValue(0.0);
        }
    }

    pub fn close(&mut self) {
        if let Some(panel) = self.window.take() {
            let window: &NSWindow = panel.as_super();
            window.close();
        }
        self.status_label = None;
    }

    fn build_panel(mtm: MainThreadMarker, frame: NSRect) -> Retained<NSPanel> {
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
        panel
    }

    fn attach_backdrop(mtm: MainThreadMarker, container: &NSView, bounds: NSRect) {
        let resize = NSAutoresizingMaskOptions::ViewWidthSizable
            | NSAutoresizingMaskOptions::ViewHeightSizable;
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
    }
}

impl Drop for NativeSplashPanel {
    fn drop(&mut self) {
        self.close();
    }
}
