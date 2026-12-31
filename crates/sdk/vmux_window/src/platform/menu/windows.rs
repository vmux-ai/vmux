use std::collections::HashMap;
use std::iter::once;
use std::ptr::{null, null_mut};

use bevy_app::{App, Plugin, PostUpdate, Startup};
use bevy_ecs::prelude::*;
use windows_sys::Win32::Foundation::{HWND, POINT};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreateMenu, CreatePopupMenu, DrawMenuBar, EnableMenuItem, GetCursorPos,
    MF_BYCOMMAND, MF_BYPOSITION, MF_ENABLED, MF_GRAYED, MF_POPUP, MF_SEPARATOR, MF_STRING,
    ModifyMenuW, PostMessageW, SetForegroundWindow, TPM_LEFTALIGN, TPM_RETURNCMD, TPM_RIGHTBUTTON,
    TrackPopupMenu, WM_NULL,
};

use handles::{Win32MenuEntry, Win32PopupMenu, Win32SubmenuEntry, WindowsMenuHost};
use items::{Win32Accel, Win32PredefinedLabel};

use crate::menu::accelerator::AcceleratorSpec;
use crate::menu::native::{NativeMenu, NativeMenuSet};
use crate::menu::{Entry, EventSender, NativeMenuWindow, Predefined, Separator, Submenu};

mod handles;
mod items;

const FIRST_COMMAND_ID: u16 = 1000;

pub(crate) struct WindowsMenuPlatformPlugin;

impl Plugin for WindowsMenuPlatformPlugin {
    fn build(&self, app: &mut App) {
        app.init_non_send::<WindowsMenuHost>()
            .add_systems(Startup, probe_availability.in_set(NativeMenuSet::Probe))
            .add_systems(
                PostUpdate,
                (
                    probe_availability.in_set(NativeMenuSet::Probe),
                    (sync_bar_changes, rebuild_bar, present_context)
                        .chain()
                        .in_set(NativeMenuSet::Present),
                ),
            );
    }
}

fn probe_availability(mut native: Single<&mut NativeMenu>) {
    native.available = true;
}

fn sync_bar_changes(
    native: Single<&NativeMenu>,
    host: NonSend<WindowsMenuHost>,
    submenus: Query<(Entity, Ref<Submenu>)>,
    entries: Query<(Entity, Ref<Entry>)>,
) {
    if native.pending_clear_bar || native.pending_bar.is_some() || host.hwnd.is_null() {
        return;
    }
    let mut redrawn = false;
    for (entity, submenu) in &submenus {
        if submenu.is_changed()
            && let Some(sub) = host.submenus.get(&entity)
        {
            let flags = MF_BYPOSITION | MF_POPUP | if submenu.enabled { 0 } else { MF_GRAYED };
            let wide: Vec<u16> = submenu.title.encode_utf16().chain(once(0)).collect();
            unsafe {
                ModifyMenuW(
                    sub.parent,
                    sub.position,
                    flags,
                    sub.handle as usize,
                    wide.as_ptr(),
                );
            }
            redrawn = true;
        }
    }
    for (entity, entry) in &entries {
        if entry.is_changed()
            && let Some(item) = host.items.get(&entity)
        {
            let display = match item.accelerator {
                Some(spec) => format!("{}\t{}", entry.label, String::from(spec)),
                None => entry.label.clone(),
            };
            let wide: Vec<u16> = display.encode_utf16().chain(once(0)).collect();
            let state = if entry.enabled { MF_ENABLED } else { MF_GRAYED };
            unsafe {
                ModifyMenuW(
                    item.parent,
                    u32::from(item.command_id),
                    MF_BYCOMMAND | MF_STRING | state,
                    usize::from(item.command_id),
                    wide.as_ptr(),
                );
                EnableMenuItem(
                    item.parent,
                    u32::from(item.command_id),
                    MF_BYCOMMAND | state,
                );
            }
            redrawn = true;
        }
    }
    if redrawn {
        unsafe {
            DrawMenuBar(host.hwnd);
        }
    }
}

fn rebuild_bar(
    mut native: Single<&mut NativeMenu>,
    mut host: NonSendMut<WindowsMenuHost>,
    sender: Res<EventSender>,
    children_q: Query<&Children>,
    submenus: Query<&Submenu>,
    entries: Query<&Entry>,
    predefined: Query<&Predefined>,
    separators: Query<(), With<Separator>>,
) {
    if native.pending_clear_bar {
        native.pending_clear_bar = false;
        *host = WindowsMenuHost::default();
    }
    let Some(bar_entity) = native.pending_bar.take() else {
        return;
    };
    *host = WindowsMenuHost::default();
    let Some(NativeMenuWindow(raw_hwnd)) = native.pending_bar_window.take() else {
        return;
    };
    let root = if raw_hwnd != 0 {
        unsafe { CreateMenu() }
    } else {
        null_mut()
    };
    if root.is_null() {
        return;
    }
    let (mut built_submenus, mut built_items, mut command_ids, mut accels) =
        (HashMap::new(), HashMap::new(), HashMap::new(), Vec::new());
    let mut next_cmd = FIRST_COMMAND_ID;
    let mut stack = vec![(root, bar_entity)];
    while let Some((parent, entity)) = stack.pop() {
        let Ok(children) = children_q.get(entity) else {
            continue;
        };
        for (position, child) in children.iter().enumerate() {
            if let Ok(submenu) = submenus.get(child) {
                let sub = unsafe { CreatePopupMenu() };
                if sub.is_null() {
                    continue;
                }
                let flags = MF_POPUP | if submenu.enabled { 0 } else { MF_GRAYED };
                let wide: Vec<u16> = submenu.title.encode_utf16().chain(once(0)).collect();
                unsafe { AppendMenuW(parent, flags, sub as usize, wide.as_ptr()) };
                let sub_entry = Win32SubmenuEntry {
                    parent,
                    position: position as u32,
                    handle: sub,
                };
                built_submenus.insert(child, sub_entry);
                stack.push((sub, child));
            } else if let Ok(entry) = entries.get(child) {
                let cmd = next_cmd;
                next_cmd = next_cmd.saturating_add(1);
                let spec = entry
                    .accelerator
                    .as_deref()
                    .and_then(|raw| AcceleratorSpec::try_from(raw).ok());
                if let Some(accel_spec) = spec
                    && let Ok(accel) = Win32Accel::try_from((accel_spec, cmd))
                {
                    accels.push(accel.0);
                }
                let display = spec.map_or_else(
                    || entry.label.clone(),
                    |s| format!("{}\t{}", entry.label, String::from(s)),
                );
                let flags = MF_STRING | if entry.enabled { 0 } else { MF_GRAYED };
                let wide: Vec<u16> = display.encode_utf16().chain(once(0)).collect();
                unsafe { AppendMenuW(parent, flags, usize::from(cmd), wide.as_ptr()) };
                if let Some(id) = &entry.id {
                    command_ids.insert(cmd, id.clone());
                }
                let item_entry = Win32MenuEntry {
                    parent,
                    command_id: cmd,
                    accelerator: spec,
                };
                built_items.insert(child, item_entry);
            } else if let Ok(kind) = predefined.get(child) {
                let cmd = next_cmd;
                next_cmd = next_cmd.saturating_add(1);
                let label = Win32PredefinedLabel::from(*kind).0;
                let wide: Vec<u16> = label.encode_utf16().chain(once(0)).collect();
                unsafe { AppendMenuW(parent, MF_STRING, usize::from(cmd), wide.as_ptr()) };
            } else if separators.contains(child) {
                unsafe { AppendMenuW(parent, MF_SEPARATOR, 0, null()) };
            }
        }
    }
    *host = WindowsMenuHost::from((
        raw_hwnd as HWND,
        root,
        accels,
        sender.clone(),
        command_ids,
        built_submenus,
        built_items,
    ));
}

fn present_context(
    mut native: Single<&mut NativeMenu>,
    sender: Res<EventSender>,
    children_q: Query<&Children>,
    submenus: Query<&Submenu>,
    entries: Query<&Entry>,
    separators: Query<(), With<Separator>>,
) {
    let Some((root, view_addr)) = native.pending_context.take() else {
        return;
    };
    if view_addr == 0 {
        return;
    }
    let handle = unsafe { CreatePopupMenu() };
    if handle.is_null() {
        return;
    }
    let mut command_ids = HashMap::new();
    let mut next_cmd = FIRST_COMMAND_ID;
    let mut stack = vec![(handle, root)];
    while let Some((parent, entity)) = stack.pop() {
        let Ok(children) = children_q.get(entity) else {
            continue;
        };
        for child in children.iter() {
            if let Ok(submenu) = submenus.get(child) {
                let sub = unsafe { CreatePopupMenu() };
                if sub.is_null() {
                    continue;
                }
                let flags = MF_POPUP | if submenu.enabled { 0 } else { MF_GRAYED };
                let wide: Vec<u16> = submenu.title.encode_utf16().chain(once(0)).collect();
                unsafe { AppendMenuW(parent, flags, sub as usize, wide.as_ptr()) };
                stack.push((sub, child));
            } else if let Ok(entry) = entries.get(child) {
                let cmd = next_cmd;
                next_cmd = next_cmd.saturating_add(1);
                let flags = MF_STRING | if entry.enabled { 0 } else { MF_GRAYED };
                let wide: Vec<u16> = entry.label.encode_utf16().chain(once(0)).collect();
                unsafe { AppendMenuW(parent, flags, usize::from(cmd), wide.as_ptr()) };
                if let Some(id) = &entry.id {
                    command_ids.insert(cmd, id.clone());
                }
            } else if separators.contains(child) {
                unsafe { AppendMenuW(parent, MF_SEPARATOR, 0, null()) };
            }
        }
    }
    let popup = Win32PopupMenu {
        handle,
        command_ids,
    };
    let hwnd = view_addr as HWND;
    let mut point = POINT { x: 0, y: 0 };
    unsafe {
        GetCursorPos(&mut point);
        SetForegroundWindow(hwnd);
        let chosen = TrackPopupMenu(
            popup.handle,
            TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_LEFTALIGN,
            point.x,
            point.y,
            0,
            hwnd,
            null(),
        );
        PostMessageW(hwnd, WM_NULL, 0, 0);
        if chosen > 0
            && let Some(id) = popup.command_ids.get(&(chosen as u16))
        {
            let _ = sender.send(id.clone());
        }
    }
}
