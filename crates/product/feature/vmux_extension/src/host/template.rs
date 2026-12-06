use std::path::{Component, Path};

pub(crate) struct Template(String);

impl Template {
    pub(crate) fn new(source: impl Into<String>) -> Self {
        Self(source.into())
    }

    pub(crate) fn render(mut self, replacements: &[(&str, String)]) -> Result<String, String> {
        for (placeholder, value) in replacements {
            let count = self.0.matches(placeholder).count();
            if count != 1 {
                return Err(format!(
                    "template placeholder {placeholder} occurred {count} times"
                ));
            }
            self.0 = self.0.replace(placeholder, value);
        }
        if self.0.contains("__VMUX_") {
            return Err("template contains unresolved vmux placeholder".into());
        }
        Ok(self.0)
    }

    pub(crate) fn render_worker_loader(
        runtime: &str,
        patch: &str,
        original: &str,
        loader_file: &str,
        is_module: bool,
    ) -> Result<String, String> {
        let mut paths = [runtime, patch, original];
        for path in &mut paths {
            while let Some(rest) = path.strip_prefix('/').or_else(|| path.strip_prefix("./")) {
                *path = rest;
            }
            if path.is_empty()
                || Path::new(path)
                    .components()
                    .any(|c| !matches!(c, Component::Normal(_) | Component::CurDir))
            {
                return Err("manifest service worker path is invalid".into());
            }
        }
        if [loader_file, paths[1], paths[0]].contains(&paths[2]) {
            return Err("manifest service worker is already generated".into());
        }
        let mut loader = String::new();
        for path in paths {
            let spec = if is_module {
                serde_json::to_string(&format!("./{path}"))
            } else {
                serde_json::to_string(path)
            }
            .map_err(|e| e.to_string())?;
            if is_module {
                loader.push_str(&format!("import {spec};\n"));
            } else {
                loader.push_str(&format!("importScripts({spec});\n"));
            }
        }
        Ok(loader)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_each_placeholder_exactly_once() {
        assert_eq!(
            Template::new("x=__VMUX_X__")
                .render(&[("__VMUX_X__", "1".into())])
                .unwrap(),
            "x=1"
        );
        assert!(
            Template::new("x")
                .render(&[("__VMUX_X__", "1".into())])
                .is_err()
        );
        assert!(
            Template::new("__VMUX_X____VMUX_X__")
                .render(&[("__VMUX_X__", "1".into())])
                .is_err()
        );
        assert!(Template::new("__VMUX_Y__").render(&[]).is_err());
    }
}
