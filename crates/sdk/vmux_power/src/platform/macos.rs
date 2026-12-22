use std::ffi::{c_char, c_void};
use std::ptr;

use super::PowerPlatform;
use crate::{PowerSource, PowerState, SleepBlockKind};

type CFTypeRef = *const c_void;
type CFStringRef = *const c_void;
type CFArrayRef = *const c_void;
type CFDictionaryRef = *const c_void;
type CFNumberRef = *const c_void;
type CFBooleanRef = *const c_void;

const K_CF_STRING_ENCODING_UTF8: u32 = 0x0800_0100;
const K_CF_NUMBER_SINT32_TYPE: isize = 3;
const K_IO_PM_ASSERTION_LEVEL_ON: u32 = 255;

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFRelease(cf: CFTypeRef);
    fn CFStringCreateWithBytes(
        alloc: CFTypeRef,
        bytes: *const u8,
        num_bytes: isize,
        encoding: u32,
        is_external_representation: u8,
    ) -> CFStringRef;
    fn CFStringCompare(
        the_string1: CFStringRef,
        the_string2: CFStringRef,
        compare_options: usize,
    ) -> isize;
    fn CFArrayGetCount(the_array: CFArrayRef) -> isize;
    fn CFArrayGetValueAtIndex(the_array: CFArrayRef, idx: isize) -> CFTypeRef;
    fn CFDictionaryGetValue(the_dict: CFDictionaryRef, key: CFTypeRef) -> CFTypeRef;
    fn CFNumberGetValue(number: CFNumberRef, the_type: isize, value_ptr: *mut c_void) -> u8;
    fn CFBooleanGetValue(boolean: CFBooleanRef) -> u8;
}

#[link(name = "IOKit", kind = "framework")]
unsafe extern "C" {
    fn IOPMAssertionCreateWithName(
        assertion_type: CFStringRef,
        assertion_level: u32,
        assertion_name: CFStringRef,
        assertion_id: *mut u32,
    ) -> i32;
    fn IOPMAssertionRelease(assertion_id: u32) -> i32;
    fn IOPSCopyPowerSourcesInfo() -> CFTypeRef;
    fn IOPSCopyPowerSourcesList(blob: CFTypeRef) -> CFArrayRef;
    fn IOPSGetPowerSourceDescription(blob: CFTypeRef, ps: CFTypeRef) -> CFDictionaryRef;
    fn IOPSGetProvidingPowerSourceType(snapshot: CFTypeRef) -> CFStringRef;
}

#[link(name = "Foundation", kind = "framework")]
unsafe extern "C" {
    fn objc_getClass(name: *const c_char) -> *mut c_void;
    fn sel_registerName(name: *const c_char) -> *const c_void;
    fn objc_msgSend();
}

struct CfOwned(CFTypeRef);

impl Drop for CfOwned {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                CFRelease(self.0);
            }
        }
    }
}

#[derive(Debug)]
pub(crate) struct NativeAssertionGuard {
    assertion_id: Option<u32>,
}

impl Drop for NativeAssertionGuard {
    fn drop(&mut self) {
        if let Some(id) = self.assertion_id.take() {
            unsafe {
                let _ = IOPMAssertionRelease(id);
            }
        }
    }
}

pub(crate) struct Platform;

impl PowerPlatform for Platform {
    fn acquire_assertion(
        kind: SleepBlockKind,
        reason: &str,
    ) -> Result<NativeAssertionGuard, String> {
        let cf_str = |text: &str| {
            let len = isize::try_from(text.len()).unwrap_or(0);
            CfOwned(unsafe {
                CFStringCreateWithBytes(
                    ptr::null(),
                    text.as_ptr(),
                    len,
                    K_CF_STRING_ENCODING_UTF8,
                    0,
                )
            })
        };
        let assertion_name = match kind {
            SleepBlockKind::PreventAppSuspension => "PreventUserIdleSystemSleep",
            SleepBlockKind::PreventDisplaySleep => "PreventUserIdleDisplaySleep",
        };
        let cf_type = cf_str(assertion_name);
        let reason_text = if reason.is_empty() { "vmux" } else { reason };
        let cf_reason = cf_str(reason_text);
        if cf_type.0.is_null() || cf_reason.0.is_null() {
            return Err("failed to allocate CoreFoundation assertion string".to_string());
        }
        let mut assertion_id: u32 = 0;
        let status = unsafe {
            IOPMAssertionCreateWithName(
                cf_type.0,
                K_IO_PM_ASSERTION_LEVEL_ON,
                cf_reason.0,
                &mut assertion_id,
            )
        };
        if status != 0 {
            return Err(format!("IOPMAssertionCreateWithName failed: {status}"));
        }
        Ok(NativeAssertionGuard {
            assertion_id: Some(assertion_id),
        })
    }

    fn read_state() -> PowerState {
        let cf_str = |text: &str| {
            let len = isize::try_from(text.len()).unwrap_or(0);
            CfOwned(unsafe {
                CFStringCreateWithBytes(
                    ptr::null(),
                    text.as_ptr(),
                    len,
                    K_CF_STRING_ENCODING_UTF8,
                    0,
                )
            })
        };
        let mut state = PowerState::default();
        let class = unsafe { objc_getClass(c"NSProcessInfo".as_ptr()) };
        if !class.is_null() {
            let sel_info = unsafe { sel_registerName(c"processInfo".as_ptr()) };
            let get_info: unsafe extern "C" fn(*mut c_void, *const c_void) -> *mut c_void =
                unsafe { std::mem::transmute(objc_msgSend as unsafe extern "C" fn()) };
            let info = unsafe { get_info(class, sel_info) };
            if !info.is_null() {
                let sel_lpm = unsafe { sel_registerName(c"isLowPowerModeEnabled".as_ptr()) };
                let get_lpm: unsafe extern "C" fn(*mut c_void, *const c_void) -> i8 =
                    unsafe { std::mem::transmute(objc_msgSend as unsafe extern "C" fn()) };
                state.low_power_mode = unsafe { get_lpm(info, sel_lpm) != 0 };
            }
        }
        let blob = CfOwned(unsafe { IOPSCopyPowerSourcesInfo() });
        if blob.0.is_null() {
            return state;
        }
        let ac_label = cf_str("AC Power");
        let batt_label = cf_str("Battery Power");
        let providing = unsafe { IOPSGetProvidingPowerSourceType(blob.0) };
        if !providing.is_null() {
            if !ac_label.0.is_null() && unsafe { CFStringCompare(providing, ac_label.0, 0) } == 0 {
                state.source = PowerSource::Ac;
            } else if !batt_label.0.is_null()
                && unsafe { CFStringCompare(providing, batt_label.0, 0) } == 0
            {
                state.source = PowerSource::Battery;
            }
        }
        let list = CfOwned(unsafe { IOPSCopyPowerSourcesList(blob.0) });
        if list.0.is_null() {
            return state;
        }
        let key_cur = cf_str("Current Capacity");
        let key_max = cf_str("Max Capacity");
        let key_chg = cf_str("Is Charging");
        let count = unsafe { CFArrayGetCount(list.0) };
        for index in 0..count {
            let entry = unsafe { CFArrayGetValueAtIndex(list.0, index) };
            let desc = unsafe { IOPSGetPowerSourceDescription(blob.0, entry) };
            if desc.is_null() {
                continue;
            }
            let cur_ref = unsafe { CFDictionaryGetValue(desc, key_cur.0) };
            let max_ref = unsafe { CFDictionaryGetValue(desc, key_max.0) };
            if !cur_ref.is_null() && !max_ref.is_null() {
                let mut cur: i32 = 0;
                let mut max: i32 = 0;
                let cur_ok = unsafe {
                    CFNumberGetValue(
                        cur_ref,
                        K_CF_NUMBER_SINT32_TYPE,
                        (&mut cur as *mut i32).cast(),
                    )
                };
                let max_ok = unsafe {
                    CFNumberGetValue(
                        max_ref,
                        K_CF_NUMBER_SINT32_TYPE,
                        (&mut max as *mut i32).cast(),
                    )
                };
                if cur_ok != 0 && max_ok != 0 && max > 0 {
                    let pct = ((i64::from(cur) * 100) / i64::from(max)).clamp(0, 100) as u8;
                    state.battery_percent = Some(pct);
                }
            }
            let chg_ref = unsafe { CFDictionaryGetValue(desc, key_chg.0) };
            if !chg_ref.is_null() && unsafe { CFBooleanGetValue(chg_ref) } != 0 {
                state.charging = true;
            }
        }
        state
    }
}
