use crate::url::IosVersion;
use std::option::Option;
use std::path::PathBuf;
use std::string::String;

#[derive(bevy_ecs::prelude::Component, Clone)]
pub struct Axe {
    pub path: PathBuf,
}

impl Axe {
    pub const BIN: &'static str = "axe";

    pub(super) fn at(path: PathBuf) -> Self {
        Self { path }
    }
}

#[derive(bevy_ecs::prelude::Component, Debug, Clone, PartialEq, Eq)]
pub struct SimulatorDevice {
    pub udid: String,
    pub name: String,
    pub version: Option<IosVersion>,
}

pub(crate) struct PngHeader<'a>(pub(crate) &'a [u8]);

impl From<PngHeader<'_>> for Option<(u32, u32)> {
    fn from(header: PngHeader<'_>) -> Self {
        let bytes = header.0;
        if bytes.get(..8)? != b"\x89PNG\r\n\x1a\n" || bytes.get(12..16)? != b"IHDR" {
            return None;
        }
        let width = u32::from_be_bytes(bytes.get(16..20)?.try_into().ok()?);
        let height = u32::from_be_bytes(bytes.get(20..24)?.try_into().ok()?);
        (width > 0 && height > 0).then_some((width, height))
    }
}

pub(crate) struct AccessibilityTree<'a>(pub(crate) &'a [u8]);

impl From<AccessibilityTree<'_>> for Option<(f32, f32)> {
    fn from(tree: AccessibilityTree<'_>) -> Self {
        let parsed: serde_json::Value = serde_json::from_slice(tree.0).ok()?;
        let root = match &parsed {
            serde_json::Value::Array(items) => items.first()?,
            other => other,
        };
        let frame = root.get("frame")?;
        let width = frame.get("width")?.as_f64()? as f32;
        let height = frame.get("height")?.as_f64()? as f32;
        if width <= 0.0 || height <= 0.0 {
            return None;
        }
        Some((width, height))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_point_size_off_the_accessibility_root() {
        let object = br#"{"AXLabel":"Settings","frame":{"x":0,"y":0,"width":402,"height":874}}"#;
        let array = br#"[{"frame":{"x":0,"y":0,"width":402,"height":874}}]"#;

        assert_eq!(
            Option::<(f32, f32)>::from(AccessibilityTree(object)),
            Some((402.0, 874.0))
        );
        assert_eq!(
            Option::<(f32, f32)>::from(AccessibilityTree(array)),
            Some((402.0, 874.0))
        );
    }

    #[test]
    fn an_empty_or_degenerate_accessibility_tree_has_no_point_size() {
        assert_eq!(Option::<(f32, f32)>::from(AccessibilityTree(b"[]")), None);
        assert_eq!(Option::<(f32, f32)>::from(AccessibilityTree(b"{}")), None);
        assert_eq!(
            Option::<(f32, f32)>::from(AccessibilityTree(br#"{"frame":{"width":0,"height":0}}"#)),
            None
        );
    }

    #[test]
    fn reads_pixel_size_from_a_png_header() {
        let mut bytes = vec![0; 24];
        bytes[..8].copy_from_slice(b"\x89PNG\r\n\x1a\n");
        bytes[12..16].copy_from_slice(b"IHDR");
        bytes[16..20].copy_from_slice(&1206u32.to_be_bytes());
        bytes[20..24].copy_from_slice(&2622u32.to_be_bytes());

        assert_eq!(
            Option::<(u32, u32)>::from(PngHeader(&bytes)),
            Some((1206, 2622))
        );
        assert_eq!(Option::<(u32, u32)>::from(PngHeader(b"not png")), None);
    }
}
