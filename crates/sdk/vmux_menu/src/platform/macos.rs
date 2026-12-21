use std::ffi::c_void;

use muda::{ContextMenu as MudaContextMenu, Menu};
use objc2_foundation::MainThreadMarker;

use super::MenuPlatform;
use crate::NativeMenuWindow;

pub(crate) struct Host;

impl MenuPlatform for Host {
    fn available() -> bool {
        MainThreadMarker::new().is_some()
    }

    fn init_menu_bar(menu: &Menu, _window: Option<NativeMenuWindow>) {
        menu.init_for_nsapp();
    }

    fn show_context_menu(menu: &Menu, view: usize) {
        if view != 0 {
            unsafe {
                menu.show_context_menu_for_nsview(view as *mut c_void, None);
            }
        }
    }
}
