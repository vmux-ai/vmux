use crate::transport::HostEffect;

pub struct PageScript(pub String);

impl From<PageScript> for HostEffect {
    fn from(script: PageScript) -> Self {
        Self::RunScript { script: script.0 }
    }
}
