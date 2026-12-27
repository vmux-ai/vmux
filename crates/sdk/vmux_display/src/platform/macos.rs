use std::ffi::c_void;
use std::ptr::null_mut;

use bevy_app::{App, Plugin, Startup, Update};
use bevy_ecs::prelude::{IntoScheduleConfigs, MessageWriter, Res, on_message};

use crate::backend::{DisplayBackend, DisplaySnapshot};
use crate::components::{
    DisplayBounds, DisplayId, DisplayName, DisplayRefreshRate, DisplayScaleFactor, DisplayWorkArea,
    RefreshDisplaysRequest,
};
use crate::{DisplaySnapshotsSampled, DisplayStage};

type CGDirectDisplayID = u32;
type CGError = i32;

#[repr(C)]
#[derive(Clone, Copy)]
struct CGPoint {
    x: f64,
    y: f64,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct CGSize {
    width: f64,
    height: f64,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct CGRect {
    origin: CGPoint,
    size: CGSize,
}

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGGetActiveDisplayList(
        max_displays: u32,
        active_displays: *mut CGDirectDisplayID,
        display_count: *mut u32,
    ) -> CGError;
    fn CGMainDisplayID() -> CGDirectDisplayID;
    fn CGDisplayBounds(display: CGDirectDisplayID) -> CGRect;
    fn CGDisplayCopyDisplayMode(display: CGDirectDisplayID) -> *const c_void;
    fn CGDisplayModeGetPixelWidth(mode: *const c_void) -> usize;
    fn CGDisplayModeGetRefreshRate(mode: *const c_void) -> f64;
    fn CGDisplayModeRelease(mode: *const c_void);
}

pub(crate) struct PlatformDisplayPlugin;

impl Plugin for PlatformDisplayPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, sample_native.in_set(DisplayStage::Sample))
            .add_systems(
                Update,
                sample_native
                    .in_set(DisplayStage::Sample)
                    .run_if(on_message::<RefreshDisplaysRequest>),
            );
    }
}

fn sample_native(
    backend: Res<DisplayBackend>,
    mut sampled: MessageWriter<DisplaySnapshotsSampled>,
) {
    if !matches!(backend.as_ref(), DisplayBackend::Native) {
        return;
    }
    let mut count: u32 = 0;
    let status = unsafe { CGGetActiveDisplayList(0, null_mut(), &mut count) };
    if status != 0 || count == 0 {
        sampled.write(DisplaySnapshotsSampled(Vec::new()));
        return;
    }
    let mut ids = vec![0u32; count as usize];
    let status = unsafe { CGGetActiveDisplayList(count, ids.as_mut_ptr(), &mut count) };
    if status != 0 {
        sampled.write(DisplaySnapshotsSampled(Vec::new()));
        return;
    }
    ids.truncate(count as usize);

    let main_id = unsafe { CGMainDisplayID() };
    let mut snapshots = Vec::with_capacity(ids.len());
    for display_id in ids {
        let rect = unsafe { CGDisplayBounds(display_id) };
        let x = rect.origin.x.round() as i32;
        let y = rect.origin.y.round() as i32;
        let width = rect.size.width.max(0.0).round() as u32;
        let height = rect.size.height.max(0.0).round() as u32;

        let mut scale = 1.0_f32;
        let mut refresh = None;
        let mode = unsafe { CGDisplayCopyDisplayMode(display_id) };
        if !mode.is_null() {
            let pixel_width = unsafe { CGDisplayModeGetPixelWidth(mode) } as f64;
            if rect.size.width > 0.0 && pixel_width > 0.0 {
                let ratio = pixel_width / rect.size.width;
                if ratio.is_finite() && ratio > 0.0 {
                    scale = ratio as f32;
                }
            }
            let hz = unsafe { CGDisplayModeGetRefreshRate(mode) };
            if hz.is_finite() && hz > 0.0 {
                refresh = Some(hz as f32);
            }
            unsafe { CGDisplayModeRelease(mode) };
        }

        snapshots.push(DisplaySnapshot {
            id: DisplayId(format!("cg:{display_id}")),
            name: DisplayName(format!("Display {display_id}")),
            bounds: DisplayBounds {
                x,
                y,
                width,
                height,
            },
            work_area: DisplayWorkArea {
                x,
                y,
                width,
                height,
            },
            scale_factor: DisplayScaleFactor(scale),
            refresh_rate: DisplayRefreshRate(refresh),
            is_primary: display_id == main_id,
        });
    }
    sampled.write(DisplaySnapshotsSampled(snapshots));
}
