#[derive(Clone, Debug, Default)]
pub struct CommandLineConfig {
    pub switches: Vec<&'static str>,
    pub switch_values: Vec<(&'static str, &'static str)>,
    pub browser_process_switch_values: Vec<(String, String)>,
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
