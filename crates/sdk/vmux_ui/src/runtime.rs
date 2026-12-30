#[cfg(not(target_arch = "wasm32"))]
use std::time::{Duration, SystemTime, UNIX_EPOCH};

#[cfg(target_arch = "wasm32")]
use gloo_timers::future::TimeoutFuture;
#[cfg(not(target_arch = "wasm32"))]
use tokio::time::sleep;

pub enum Platform {
    Now,
}

impl From<Platform> for i64 {
    fn from(_: Platform) -> Self {
        #[cfg(target_arch = "wasm32")]
        {
            js_sys::Date::now() as i64
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let elapsed = SystemTime::now().duration_since(UNIX_EPOCH).ok();
            elapsed.map_or(0, |d| d.as_millis() as i64)
        }
    }
}

impl Platform {
    #[cfg(target_arch = "wasm32")]
    pub async fn sleep(ms: u32) {
        TimeoutFuture::new(ms).await;
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub async fn sleep(ms: u32) {
        sleep(Duration::from_millis(u64::from(ms))).await;
    }
}
