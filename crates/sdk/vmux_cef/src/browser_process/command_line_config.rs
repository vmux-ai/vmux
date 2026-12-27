#[derive(Clone, Debug, Default)]
pub struct CommandLineConfig {
    pub switches: Vec<&'static str>,
    pub switch_values: Vec<(&'static str, &'static str)>,
    pub browser_process_switch_values: Vec<(String, String)>,
}

impl CommandLineConfig {
    pub fn with_switch(mut self, name: &'static str) -> Self {
        self.switches.push(name);
        self
    }

    pub fn with_switch_value(mut self, name: &'static str, value: &'static str) -> Self {
        self.switch_values.push((name, value));
        self
    }

    pub fn with_browser_process_switch_value(
        mut self,
        name: impl Into<String>,
        value: impl Into<String>,
    ) -> Self {
        self.browser_process_switch_values
            .push((name.into(), value.into()));
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_uses_real_macos_keychain() {
        let forbidden = ["use", "-mock", "-keychain"].concat();

        assert!(
            !CommandLineConfig::default()
                .switches
                .contains(&forbidden.as_str())
        );
    }
}
