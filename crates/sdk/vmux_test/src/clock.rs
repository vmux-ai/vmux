use bevy_app::{App, Plugin};
use vmux_time::Clock;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FakeClockPlugin {
    pub start_unix_millis: i64,
}

impl FakeClockPlugin {
    pub const DEFAULT_UNIX_MILLIS: i64 = 1_700_000_000_000;

    pub const fn at(start_unix_millis: i64) -> Self {
        Self { start_unix_millis }
    }
}

impl Default for FakeClockPlugin {
    fn default() -> Self {
        Self::at(Self::DEFAULT_UNIX_MILLIS)
    }
}

impl Plugin for FakeClockPlugin {
    fn build(&self, app: &mut App) {
        app.insert_resource(Clock::fake(self.start_unix_millis));
    }

    fn is_unique(&self) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::TestApp;

    #[test]
    fn fake_clock_plugin_overrides_clock_and_advances_deterministically() {
        let mut harness = TestApp::default().with_plugin(FakeClockPlugin::at(42_000));
        assert_eq!(harness.assert_resource::<Clock>().unix_millis(), 42_000);
        harness.advance(Duration::from_millis(250));
        assert_eq!(harness.assert_resource::<Clock>().unix_millis(), 42_250);
    }
}
