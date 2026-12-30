use std::path::{Component, Path};

pub(crate) struct RenderedTemplate<'a> {
    pub(crate) source: &'a str,
    pub(crate) replacements: &'a [(&'a str, String)],
}

impl TryFrom<RenderedTemplate<'_>> for String {
    type Error = String;

    fn try_from(template: RenderedTemplate<'_>) -> Result<Self, Self::Error> {
        let mut rendered = template.source.to_string();
        for (placeholder, value) in template.replacements {
            let count = rendered.matches(placeholder).count();
            if count != 1 {
                return Err(format!(
                    "template placeholder {placeholder} occurred {count} times"
                ));
            }
            rendered = rendered.replace(placeholder, value);
        }
        if rendered.contains("__VMUX_") {
            return Err("template contains unresolved vmux placeholder".into());
        }
        Ok(rendered)
    }
}

pub(crate) struct WorkerLoaderScript<'a> {
    pub(crate) runtime: &'a str,
    pub(crate) patch: &'a str,
    pub(crate) original: &'a str,
    pub(crate) loader_file: &'a str,
    pub(crate) is_module: bool,
}

impl TryFrom<WorkerLoaderScript<'_>> for String {
    type Error = String;

    fn try_from(script: WorkerLoaderScript<'_>) -> Result<Self, Self::Error> {
        let mut paths = [script.runtime, script.patch, script.original];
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
        if [script.loader_file, paths[1], paths[0]].contains(&paths[2]) {
            return Err("manifest service worker is already generated".into());
        }
        let mut loader = String::new();
        for path in paths {
            let spec = if script.is_module {
                serde_json::to_string(&format!("./{path}"))
            } else {
                serde_json::to_string(path)
            }
            .map_err(|e| e.to_string())?;
            if script.is_module {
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
            String::try_from(RenderedTemplate {
                source: "x=__VMUX_X__",
                replacements: &[("__VMUX_X__", "1".into())],
            })
            .unwrap(),
            "x=1"
        );
        assert!(
            String::try_from(RenderedTemplate {
                source: "x",
                replacements: &[("__VMUX_X__", "1".into())],
            })
            .is_err()
        );
        assert!(
            String::try_from(RenderedTemplate {
                source: "__VMUX_X____VMUX_X__",
                replacements: &[("__VMUX_X__", "1".into())],
            })
            .is_err()
        );
        assert!(
            String::try_from(RenderedTemplate {
                source: "__VMUX_Y__",
                replacements: &[],
            })
            .is_err()
        );
    }
}
