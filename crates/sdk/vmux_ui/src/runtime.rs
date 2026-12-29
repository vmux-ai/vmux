#[cfg(not(target_arch = "wasm32"))]
use std::time::{Duration, SystemTime, UNIX_EPOCH};

#[cfg(target_arch = "wasm32")]
use gloo_timers::future::TimeoutFuture;
#[cfg(not(target_arch = "wasm32"))]
use tokio::time::sleep;

pub enum Platform {}

impl Platform {
    #[cfg(target_arch = "wasm32")]
    pub fn now() -> i64 {
        js_sys::Date::now() as i64
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn now() -> i64 {
        let elapsed = SystemTime::now().duration_since(UNIX_EPOCH).ok();
        elapsed.map_or(0, |d| d.as_millis() as i64)
    }

    #[cfg(target_arch = "wasm32")]
    pub async fn sleep(ms: u32) {
        TimeoutFuture::new(ms).await;
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub async fn sleep(ms: u32) {
        sleep(Duration::from_millis(u64::from(ms))).await;
    }

    #[cfg(target_arch = "wasm32")]
    pub fn random_index(len: usize) -> usize {
        let pick = (js_sys::Math::random() * len as f64) as usize;
        pick.checked_rem(len).unwrap_or(0)
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn random_index(len: usize) -> usize {
        (Self::now() as usize).checked_rem(len).unwrap_or(0)
    }
}
