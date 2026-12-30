use crate::transport::HostEffect;

pub struct PageScript(String);

impl PageScript {
    pub fn run(script: impl Into<String>) {
        let _ = bool::from(HostEffect::RunScript {
            script: Self(script.into()).0,
        });
    }
}
