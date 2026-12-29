pub struct PageScript(String);

impl PageScript {
    pub fn run(script: impl Into<String>) {
        crate::transport::HostBinding::run_script(Self(script.into()).0);
    }
}
