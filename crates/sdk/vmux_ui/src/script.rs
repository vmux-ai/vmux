pub struct PageScript(String);

impl PageScript {
    pub fn run(script: impl Into<String>) {
        Self(script.into()).execute();
    }

    fn execute(self) {
        crate::transport::HostBinding::run_script(self.0);
    }
}
