use crate::transport::{HostBinding, HostEffect};

pub struct PageScript(String);

impl PageScript {
    pub fn run(script: impl Into<String>) {
        HostBinding::emit_effect(HostEffect::RunScript {
            script: Self(script.into()).0,
        });
    }
}
