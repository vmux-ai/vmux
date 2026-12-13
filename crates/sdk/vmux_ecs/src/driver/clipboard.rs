#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(not(any(target_os = "macos", target_os = "linux")))]
mod other;

pub struct Clipboard;

impl Clipboard {
    pub fn write(text: String) {
        if text.is_empty() {
            return;
        }
        bevy_tasks::IoTaskPool::get_or_init(bevy_tasks::TaskPool::new)
            .spawn(async move {
                let _ = Self::write_blocking(&text);
            })
            .detach();
    }
}
