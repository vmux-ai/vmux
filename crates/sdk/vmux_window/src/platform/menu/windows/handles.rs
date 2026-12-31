use std::collections::HashMap;
use std::ptr::null_mut;

use bevy_ecs::prelude::Entity;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    ACCEL, CreateAcceleratorTableW, DestroyAcceleratorTable, DestroyMenu, DrawMenuBar, HACCEL,
    HMENU, SetMenu, WM_COMMAND, WM_NCDESTROY,
};

use crate::menu::EventSender;
use crate::menu::accelerator::AcceleratorSpec;

const MENU_SUBCLASS_ID: usize = 0x564D_5558;

pub(super) struct Win32MenuDispatch {
    pub(super) sender: EventSender,
    pub(super) command_ids: HashMap<u16, String>,
}

pub(super) struct Win32MenuEntry {
    pub(super) parent: HMENU,
    pub(super) command_id: u16,
    pub(super) accelerator: Option<AcceleratorSpec>,
}

pub(super) struct Win32SubmenuEntry {
    pub(super) parent: HMENU,
    pub(super) position: u32,
    pub(super) handle: HMENU,
}

pub(super) struct WindowsMenuHost {
    pub(super) hwnd: HWND,
    menu_bar: HMENU,
    accel_table: HACCEL,
    _dispatch: Option<Box<Win32MenuDispatch>>,
    pub(super) submenus: HashMap<Entity, Win32SubmenuEntry>,
    pub(super) items: HashMap<Entity, Win32MenuEntry>,
}

impl Default for WindowsMenuHost {
    fn default() -> Self {
        Self {
            hwnd: null_mut(),
            menu_bar: null_mut(),
            accel_table: null_mut(),
            _dispatch: None,
            submenus: HashMap::new(),
            items: HashMap::new(),
        }
    }
}

impl Drop for WindowsMenuHost {
    fn drop(&mut self) {
        if !self.hwnd.is_null() {
            unsafe {
                SetMenu(self.hwnd, null_mut());
                DrawMenuBar(self.hwnd);
                RemoveWindowSubclass(self.hwnd, Some(menu_subclass_proc), MENU_SUBCLASS_ID);
            }
        }
        if !self.menu_bar.is_null() {
            unsafe {
                DestroyMenu(self.menu_bar);
            }
        }
        if !self.accel_table.is_null() {
            unsafe {
                DestroyAcceleratorTable(self.accel_table);
            }
        }
    }
}

impl
    From<(
        HWND,
        HMENU,
        Vec<ACCEL>,
        EventSender,
        HashMap<u16, String>,
        HashMap<Entity, Win32SubmenuEntry>,
        HashMap<Entity, Win32MenuEntry>,
    )> for WindowsMenuHost
{
    fn from(
        (hwnd, menu_bar, accels, sender, command_ids, submenus, items): (
            HWND,
            HMENU,
            Vec<ACCEL>,
            EventSender,
            HashMap<u16, String>,
            HashMap<Entity, Win32SubmenuEntry>,
            HashMap<Entity, Win32MenuEntry>,
        ),
    ) -> Self {
        let accel_table = if accels.is_empty() {
            null_mut()
        } else {
            unsafe { CreateAcceleratorTableW(accels.as_ptr(), accels.len() as i32) }
        };
        let dispatch = Box::new(Win32MenuDispatch {
            sender,
            command_ids,
        });
        let dispatch_ptr: *const Win32MenuDispatch = dispatch.as_ref();
        unsafe {
            SetWindowSubclass(
                hwnd,
                Some(menu_subclass_proc),
                MENU_SUBCLASS_ID,
                dispatch_ptr as usize,
            );
            SetMenu(hwnd, menu_bar);
            DrawMenuBar(hwnd);
        }
        Self {
            hwnd,
            menu_bar,
            accel_table,
            _dispatch: Some(dispatch),
            submenus,
            items,
        }
    }
}

pub(super) struct Win32PopupMenu {
    pub(super) handle: HMENU,
    pub(super) command_ids: HashMap<u16, String>,
}

impl Drop for Win32PopupMenu {
    fn drop(&mut self) {
        if !self.handle.is_null() {
            unsafe {
                DestroyMenu(self.handle);
            }
        }
    }
}

unsafe extern "system" fn menu_subclass_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _uid: usize,
    ref_data: usize,
) -> LRESULT {
    if msg == WM_COMMAND && ref_data != 0 {
        let cmd_id = (wparam & 0xFFFF) as u16;
        let dispatch = unsafe { &*(ref_data as *const Win32MenuDispatch) };
        if let Some(id) = dispatch.command_ids.get(&cmd_id) {
            let _ = dispatch.sender.send(id.clone());
            return 0;
        }
    }
    if msg == WM_NCDESTROY {
        unsafe {
            RemoveWindowSubclass(hwnd, Some(menu_subclass_proc), MENU_SUBCLASS_ID);
        }
    }
    unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) }
}
