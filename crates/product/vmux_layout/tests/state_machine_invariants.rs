use std::fmt::Display;

#[path = "state_machine_invariants/core_layout.rs"]
mod core_layout;
#[cfg(feature = "host")]
#[path = "state_machine_invariants/host.rs"]
mod host;
#[path = "state_machine_invariants/invariants.rs"]
mod invariants;
#[path = "state_machine_invariants/overlays_and_panels.rs"]
mod overlays_and_panels;

struct SplitMix64(u64);

impl SplitMix64 {
    fn new(seed: u64) -> Self {
        Self(seed)
    }

    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    fn next_usize(&mut self, bound: usize) -> usize {
        (self.next_u64() as usize) % bound
    }

    fn next_bool(&mut self) -> bool {
        (self.next_u64() & 1) == 1
    }

    fn next_f32(&mut self, min: f32, max: f32) -> f32 {
        let unit = (self.next_u64() >> 40) as f32 / ((1u32 << 24) as f32);
        min + (max - min) * unit
    }
}

struct TraceCtx {
    seed: u64,
    step: usize,
    trace: Vec<String>,
}

impl TraceCtx {
    fn new(seed: u64) -> Self {
        Self {
            seed,
            step: 0,
            trace: Vec::new(),
        }
    }

    fn record(&mut self, step: usize, entry: String) {
        self.step = step;
        self.trace.push(format!("[{step}] {entry}"));
    }

    fn check(&self, condition: bool, message: impl Display) {
        assert!(
            condition,
            "invariant failed (seed={}, step={}): {message}\ntrace:\n{}",
            self.seed,
            self.step,
            self.trace.join("\n")
        );
    }
}
