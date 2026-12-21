use muda::Menu;

use super::MenuPlatform;
use crate::NativeMenuWindow;

pub(crate) struct Host;

impl MenuPlatform for Host {
    fn available() -> bool {
        gtk::is_initialized()
    }

    fn init_menu_bar(_menu: &Menu, _window: Option<NativeMenuWindow>) {}

    fn show_context_menu(_menu: &Menu, _view: usize) {}
}
