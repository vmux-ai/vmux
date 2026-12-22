use super::PowerPlatform;
use crate::{PowerState, SleepBlockKind};

#[derive(Debug)]
pub(crate) struct NativeAssertionGuard;

impl Drop for NativeAssertionGuard {
    fn drop(&mut self) {}
}

pub(crate) struct Platform;

impl PowerPlatform for Platform {
    fn acquire_assertion(
        kind: SleepBlockKind,
        reason: &str,
    ) -> Result<NativeAssertionGuard, String> {
        let _ = (kind, reason);
        Ok(NativeAssertionGuard)
    }

    fn read_state() -> PowerState {
        PowerState::default()
    }
}
