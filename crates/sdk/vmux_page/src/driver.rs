#[cfg(native_host)]
pub(crate) use renderer::{
    NativeRenderer, NativeUpdate, mount_page, set_page_appearance, set_page_bounds, unmount_page,
};

#[cfg(feature = "hot-reload")]
pub(crate) fn read_stylesheet(path: &std::path::Path) -> Result<String, std::io::Error> {
    std::fs::read_to_string(path)
}

pub(crate) mod reactor;
#[cfg(native_host)]
mod renderer;
