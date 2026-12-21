use muda::{ContextMenu as MudaContextMenu, Menu};

use super::MenuPlatform;
use crate::NativeMenuWindow;

pub(crate) struct Host;

impl MenuPlatform for Host {
    fn available() -> bool {
        true
    }

    fn init_menu_bar(menu: &Menu, window: Option<NativeMenuWindow>) {
        if let Some(NativeMenuWindow(hwnd)) = window
            && hwnd != 0
        {
            let _ = unsafe { menu.init_for_hwnd(hwnd) };
        }
    }

    fn show_context_menu(menu: &Menu, view: usize) {
        if view != 0 {
            unsafe {
                menu.show_context_menu_for_hwnd(view as isize, None);
            }
        }
    }
}
