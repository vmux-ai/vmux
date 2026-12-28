use std::ffi::{c_char, c_void};
use std::mem;
use std::ptr;

use bevy_app::{App, Plugin, Startup, Update};
use bevy_ecs::prelude::*;

use crate::power::{
    MockPowerBackend, PowerSet, PowerSource, PowerState, PowerStateUpdated,
    RefreshPowerStateRequest, SleepAssertionGuard, SleepBlockKind, SleepBlocker,
};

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

pub(crate) struct PlatformPowerPlugin;

impl Plugin for PlatformPowerPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(on_insert_blocker)
            .add_systems(
                Startup,
                (sample_state.pipe(apply_state), acquire_initial_blockers)
                    .run_if(not(resource_exists::<MockPowerBackend>)),
            )
            .add_systems(
                Update,
                sample_state
                    .pipe(apply_state)
                    .run_if(not(resource_exists::<MockPowerBackend>))
                    .run_if(on_message::<RefreshPowerStateRequest>)
                    .in_set(PowerSet::Poll),
            );
    }
}

struct CfOwned(CFTypeRef);

impl From<&str> for CfOwned {
    fn from(text: &str) -> Self {
        let len = isize::try_from(text.len()).unwrap_or(0);
        Self(unsafe {
            CFStringCreateWithBytes(
                ptr::null(),
                text.as_ptr(),
                len,
                K_CF_STRING_ENCODING_UTF8,
                0,
            )
        })
    }
}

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

impl TryFrom<&SleepBlocker> for NativeAssertionGuard {
    type Error = String;

    fn try_from(blocker: &SleepBlocker) -> Result<Self, Self::Error> {
        let assertion_name = match blocker.kind {
            SleepBlockKind::PreventAppSuspension => "PreventUserIdleSystemSleep",
            SleepBlockKind::PreventDisplaySleep => "PreventUserIdleDisplaySleep",
        };
        let cf_type = CfOwned::from(assertion_name);
        let reason_text = if blocker.reason.is_empty() {
            "vmux"
        } else {
            blocker.reason.as_str()
        };
        let cf_reason = CfOwned::from(reason_text);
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
        Ok(Self {
            assertion_id: Some(assertion_id),
        })
    }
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

fn on_insert_blocker(
    trigger: On<Insert<SleepBlocker>>,
    blockers: Query<&SleepBlocker>,
    mock: Option<Res<MockPowerBackend>>,
    mut commands: Commands,
) {
    if mock.is_some() {
        return;
    }
    let entity = trigger.entity;
    let Ok(blocker) = blockers.get(entity) else {
        return;
    };
    if let Ok(native) = NativeAssertionGuard::try_from(blocker) {
        commands
            .entity(entity)
            .try_insert(SleepAssertionGuard::from(native));
    }
}

fn acquire_initial_blockers(
    mut commands: Commands,
    blockers: Populated<(Entity, &SleepBlocker), Without<SleepAssertionGuard>>,
) {
    for (entity, blocker) in &blockers {
        if let Ok(native) = NativeAssertionGuard::try_from(blocker) {
            commands
                .entity(entity)
                .insert(SleepAssertionGuard::from(native));
        }
    }
}

fn sample_state() -> PowerState {
    let mut state = PowerState::default();
    let class = unsafe { objc_getClass(c"NSProcessInfo".as_ptr()) };
    if !class.is_null() {
        let sel_info = unsafe { sel_registerName(c"processInfo".as_ptr()) };
        let get_info: unsafe extern "C" fn(*mut c_void, *const c_void) -> *mut c_void =
            unsafe { mem::transmute(objc_msgSend as unsafe extern "C" fn()) };
        let info = unsafe { get_info(class, sel_info) };
        if !info.is_null() {
            let sel_lpm = unsafe { sel_registerName(c"isLowPowerModeEnabled".as_ptr()) };
            let get_lpm: unsafe extern "C" fn(*mut c_void, *const c_void) -> i8 =
                unsafe { mem::transmute(objc_msgSend as unsafe extern "C" fn()) };
            state.low_power_mode = unsafe { get_lpm(info, sel_lpm) != 0 };
        }
    }
    let blob = CfOwned(unsafe { IOPSCopyPowerSourcesInfo() });
    if blob.0.is_null() {
        return state;
    }
    let ac_label = CfOwned::from("AC Power");
    let batt_label = CfOwned::from("Battery Power");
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
    let key_cur = CfOwned::from("Current Capacity");
    let key_max = CfOwned::from("Max Capacity");
    let key_chg = CfOwned::from("Is Charging");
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

fn apply_state(
    In(next): In<PowerState>,
    mut state: ResMut<PowerState>,
    mut updated: MessageWriter<PowerStateUpdated>,
) {
    if next != *state {
        let previous = state.clone();
        *state = next.clone();
        updated.write(PowerStateUpdated {
            previous,
            current: next,
        });
    }
}
