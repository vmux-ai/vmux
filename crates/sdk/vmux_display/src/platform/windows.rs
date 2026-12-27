use std::ffi::c_void;
use std::mem::{size_of, zeroed};
use std::ptr::{from_mut, null, null_mut};

use bevy_app::{App, Plugin, Startup, Update};
use bevy_ecs::prelude::{IntoScheduleConfigs, MessageWriter, Res, on_message};

use super::win32_codec::{Win32DeviceName, Win32DisplayRecord, Win32Rect};
use crate::backend::{DisplayBackend, DisplaySnapshot};
use crate::components::RefreshDisplaysRequest;
use crate::{DisplaySnapshotsSampled, DisplayStage};

const MONITORINFOF_PRIMARY: u32 = 0x0000_0001;
const ENUM_CURRENT_SETTINGS: u32 = 0xFFFF_FFFF;
const MDT_EFFECTIVE_DPI: u32 = 0;
const LOGPIXELSX: i32 = 88;

#[repr(C)]
#[derive(Clone, Copy)]
struct Rect {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

#[repr(C)]
struct MonitorInfoExW {
    cb_size: u32,
    rc_monitor: Rect,
    rc_work: Rect,
    dw_flags: u32,
    sz_device: [u16; 32],
}

#[repr(C)]
struct DevModeW {
    dm_device_name: [u16; 32],
    dm_spec_version: u16,
    dm_driver_version: u16,
    dm_size: u16,
    dm_driver_extra: u16,
    dm_fields: u32,
    dm_union: [u32; 4],
    dm_color: i16,
    dm_duplex: i16,
    dm_y_resolution: i16,
    dm_tt_option: i16,
    dm_collate: i16,
    dm_form_name: [u16; 32],
    dm_log_pixels: u16,
    dm_bits_per_pel: u32,
    dm_pels_width: u32,
    dm_pels_height: u32,
    dm_display_flags: u32,
    dm_display_frequency: u32,
    dm_icm_method: u32,
    dm_icm_intent: u32,
    dm_media_type: u32,
    dm_dither_type: u32,
    dm_reserved1: u32,
    dm_reserved2: u32,
    dm_panning_width: u32,
    dm_panning_height: u32,
}

const _: () = assert!(size_of::<DevModeW>() == 220);

type MonitorEnumProc = unsafe extern "system" fn(*mut c_void, *mut c_void, *mut Rect, isize) -> i32;

#[link(name = "user32")]
unsafe extern "system" {
    fn EnumDisplayMonitors(
        hdc: *mut c_void,
        lprc_clip: *const Rect,
        lpfn_enum: MonitorEnumProc,
        dw_data: isize,
    ) -> i32;
    fn GetMonitorInfoW(hmonitor: *mut c_void, lpmi: *mut MonitorInfoExW) -> i32;
    fn EnumDisplaySettingsW(
        lpsz_device_name: *const u16,
        i_mode_num: u32,
        lp_dev_mode: *mut DevModeW,
    ) -> i32;
    fn GetDC(hwnd: *mut c_void) -> *mut c_void;
    fn ReleaseDC(hwnd: *mut c_void, hdc: *mut c_void) -> i32;
}

#[link(name = "gdi32")]
unsafe extern "system" {
    fn GetDeviceCaps(hdc: *mut c_void, index: i32) -> i32;
}

#[link(name = "shcore")]
unsafe extern "system" {
    fn GetDpiForMonitor(
        hmonitor: *mut c_void,
        dpi_type: u32,
        dpi_x: *mut u32,
        dpi_y: *mut u32,
    ) -> i32;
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

unsafe extern "system" fn enum_monitor_proc(
    hmonitor: *mut c_void,
    _hdc: *mut c_void,
    _rect: *mut Rect,
    lparam: isize,
) -> i32 {
    let snapshots = unsafe { &mut *(lparam as *mut Vec<DisplaySnapshot>) };
    let mut info = MonitorInfoExW {
        cb_size: size_of::<MonitorInfoExW>() as u32,
        rc_monitor: Rect {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        },
        rc_work: Rect {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        },
        dw_flags: 0,
        sz_device: [0; 32],
    };
    if unsafe { GetMonitorInfoW(hmonitor, &mut info) } == 0 {
        return 1;
    }

    let mut dpi_x: u32 = 0;
    let mut dpi_y: u32 = 0;
    let hr = unsafe { GetDpiForMonitor(hmonitor, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y) };
    let resolved_dpi = if hr == 0 && dpi_x > 0 {
        Some(dpi_x)
    } else {
        let hdc = unsafe { GetDC(null_mut()) };
        if hdc.is_null() {
            None
        } else {
            let caps = unsafe { GetDeviceCaps(hdc, LOGPIXELSX) };
            unsafe { ReleaseDC(null_mut(), hdc) };
            (caps > 0).then_some(caps as u32)
        }
    };

    let mut dev_mode: DevModeW = unsafe { zeroed() };
    dev_mode.dm_size = size_of::<DevModeW>() as u16;
    let refresh_hz = if info.sz_device[0] != 0
        && unsafe {
            EnumDisplaySettingsW(
                info.sz_device.as_ptr(),
                ENUM_CURRENT_SETTINGS,
                &mut dev_mode,
            )
        } != 0
    {
        Some(dev_mode.dm_display_frequency)
    } else {
        None
    };

    let record = Win32DisplayRecord {
        device_name: Win32DeviceName::from(info.sz_device.as_slice()).0,
        monitor_rect: Win32Rect {
            left: info.rc_monitor.left,
            top: info.rc_monitor.top,
            right: info.rc_monitor.right,
            bottom: info.rc_monitor.bottom,
        },
        work_rect: Win32Rect {
            left: info.rc_work.left,
            top: info.rc_work.top,
            right: info.rc_work.right,
            bottom: info.rc_work.bottom,
        },
        dpi_x: resolved_dpi,
        refresh_hz,
        is_primary: (info.dw_flags & MONITORINFOF_PRIMARY) != 0,
        fallback_index: snapshots.len(),
    };
    snapshots.push(DisplaySnapshot::from(record));
    1
}

fn sample_native(
    backend: Res<DisplayBackend>,
    mut sampled: MessageWriter<DisplaySnapshotsSampled>,
) {
    if !matches!(backend.as_ref(), DisplayBackend::Native) {
        return;
    }
    let mut snapshots: Vec<DisplaySnapshot> = Vec::new();
    let data = from_mut(&mut snapshots) as isize;
    unsafe {
        let _ = EnumDisplayMonitors(null_mut(), null(), enum_monitor_proc, data);
    }
    sampled.write(DisplaySnapshotsSampled(snapshots));
}
