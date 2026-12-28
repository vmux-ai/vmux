use std::collections::BTreeMap;
use std::fmt::{self, Write};

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use serde::{Deserialize, Serialize};

use crate::seo::PageSeoMetadata;

pub struct SsgPlugin;

impl Plugin for SsgPlugin {
    fn is_unique(&self) -> bool {
        false
    }

    fn build(&self, app: &mut App) {
        if app.world().contains_resource::<SsgInstalled>() {
            return;
        }
        app.init_resource::<SsgInstalled>()
            .add_message::<PrerenderRequest>()
            .add_message::<PrerenderCompleted>()
            .configure_sets(Update, (SsgSet::Render, SsgSet::Emit).chain())
            .add_systems(Update, render_routes.in_set(SsgSet::Render))
            .add_systems(Update, emit_completed.in_set(SsgSet::Emit));
    }
}

#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
struct SsgInstalled;

#[vmux_ecs::system_set]
pub enum SsgSet {
    Render,
    Emit,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum IslandHydration {
    #[default]
    Load,
    Visible,
    Idle,
    Media(String),
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct IslandMarker {
    pub id: String,
    pub component: String,
    pub hydration: IslandHydration,
    pub props_json: String,
    pub fallback_html: String,
}

#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub struct RenderedIsland(pub String);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AssetInput<'a> {
    pub logical_path: &'a str,
    pub bytes: &'a [u8],
    pub content_type: &'a str,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssetEntry {
    pub logical_path: String,
    pub hashed_path: String,
    pub hash_hex: String,
    pub content_type: String,
    pub byte_len: usize,
}

#[derive(Component, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssetManifest {
    pub entries: BTreeMap<String, AssetEntry>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AssetManifestLookup<'a> {
    pub manifest: &'a AssetManifest,
    pub logical_path: &'a str,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HtmlDocumentInput<'a> {
    pub lang: &'a str,
    pub seo: &'a PageSeoMetadata,
    pub stylesheets: &'a [String],
    pub scripts: &'a [String],
    pub body_html: &'a str,
    pub assets: Option<&'a AssetManifest>,
}

#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub struct PrerenderHtml(pub String);

#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub struct PrerenderRoute {
    pub path: String,
    pub lang: String,
    pub stylesheets: Vec<String>,
    pub scripts: Vec<String>,
    pub body_html: String,
}

#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub struct PrerenderedDocument {
    pub path: String,
    pub html: String,
    pub byte_len: usize,
}

#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct PrerenderRequest {
    pub route: Entity,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct PrerenderCompleted {
    pub route: Entity,
    pub path: String,
    pub byte_len: usize,
}

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
struct PrerenderPendingEmit;

struct HtmlEscaped<'a>(&'a str);

impl From<HtmlEscaped<'_>> for String {
    fn from(HtmlEscaped(text): HtmlEscaped<'_>) -> Self {
        let mut out = Self::with_capacity(text.len());
        for ch in text.chars() {
            match ch {
                '&' => out.push_str("&amp;"),
                '<' => out.push_str("&lt;"),
                '>' => out.push_str("&gt;"),
                '"' => out.push_str("&quot;"),
                '\'' => out.push_str("&#x27;"),
                _ => out.push(ch),
            }
        }
        out
    }
}

struct Sha256Input<'a>(&'a [u8]);

impl From<Sha256Input<'_>> for String {
    fn from(Sha256Input(bytes): Sha256Input<'_>) -> Self {
        const K: [u32; 64] = [
            0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
            0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
            0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
            0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
            0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
            0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
            0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
            0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
            0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
            0xc67178f2,
        ];
        let mut h: [u32; 8] = [
            0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
            0x5be0cd19,
        ];
        let bit_len = (bytes.len() as u64).wrapping_mul(8);
        let mut padded = Vec::with_capacity(bytes.len() + 72);
        padded.extend_from_slice(bytes);
        padded.push(0x80);
        while (padded.len() % 64) != 56 {
            padded.push(0);
        }
        padded.extend_from_slice(&bit_len.to_be_bytes());
        for chunk in padded.chunks_exact(64) {
            let mut w = [0u32; 64];
            for (slot, word) in w.iter_mut().take(16).zip(chunk.chunks_exact(4)) {
                *slot = u32::from_be_bytes([word[0], word[1], word[2], word[3]]);
            }
            for i in 16..64 {
                let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
                let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
                w[i] = w[i - 16]
                    .wrapping_add(s0)
                    .wrapping_add(w[i - 7])
                    .wrapping_add(s1);
            }
            let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
            for (&k, &word) in K.iter().zip(&w) {
                let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
                let ch = (e & f) ^ ((!e) & g);
                let temp1 = hh
                    .wrapping_add(s1)
                    .wrapping_add(ch)
                    .wrapping_add(k)
                    .wrapping_add(word);
                let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
                let maj = (a & b) ^ (a & c) ^ (b & c);
                let temp2 = s0.wrapping_add(maj);
                hh = g;
                g = f;
                f = e;
                e = d.wrapping_add(temp1);
                d = c;
                c = b;
                b = a;
                a = temp1.wrapping_add(temp2);
            }
            for (slot, delta) in h.iter_mut().zip([a, b, c, d, e, f, g, hh]) {
                *slot = slot.wrapping_add(delta);
            }
        }
        let mut hex = Self::with_capacity(64);
        for word in h {
            let _ = write!(hex, "{word:08x}");
        }
        hex
    }
}

impl From<&IslandMarker> for RenderedIsland {
    fn from(marker: &IslandMarker) -> Self {
        let hydrate_attr = match &marker.hydration {
            IslandHydration::Load => String::from("load"),
            IslandHydration::Visible => String::from("visible"),
            IslandHydration::Idle => String::from("idle"),
            IslandHydration::Media(query) => format!("media:{query}"),
        };
        let id = String::from(HtmlEscaped(&marker.id));
        let component = String::from(HtmlEscaped(&marker.component));
        let hydrate = String::from(HtmlEscaped(&hydrate_attr));
        let props = String::from(HtmlEscaped(&marker.props_json));
        let mut out = String::with_capacity(
            id.len()
                + component.len()
                + hydrate.len()
                + props.len()
                + marker.fallback_html.len()
                + 96,
        );
        let _ = write!(
            out,
            "<vmux-island data-id=\"{id}\" data-island=\"{component}\" data-hydrate=\"{hydrate}\" data-props=\"{props}\">{}</vmux-island>",
            marker.fallback_html
        );
        Self(out)
    }
}

impl From<RenderedIsland> for String {
    fn from(island: RenderedIsland) -> Self {
        island.0
    }
}

impl fmt::Display for RenderedIsland {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl AsRef<str> for RenderedIsland {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl From<AssetInput<'_>> for AssetEntry {
    fn from(input: AssetInput<'_>) -> Self {
        let hash_hex = String::from(Sha256Input(input.bytes));
        let hash12 = hash_hex.get(..12).unwrap_or(&hash_hex);
        let (dir, file) = match input.logical_path.rfind('/') {
            Some(slash) => match input.logical_path.split_at_checked(slash + 1) {
                Some(parts) => parts,
                None => ("", input.logical_path),
            },
            None => ("", input.logical_path),
        };
        let hashed_path = match file.rfind('.') {
            Some(dot) if dot > 0 => match file.split_at_checked(dot) {
                Some((stem, ext)) => format!("{dir}{stem}.{hash12}{ext}"),
                None => format!("{dir}{file}.{hash12}"),
            },
            _ => format!("{dir}{file}.{hash12}"),
        };
        Self {
            logical_path: input.logical_path.to_string(),
            hashed_path,
            hash_hex,
            content_type: input.content_type.to_string(),
            byte_len: input.bytes.len(),
        }
    }
}

impl From<Vec<AssetEntry>> for AssetManifest {
    fn from(entries: Vec<AssetEntry>) -> Self {
        let mut map = BTreeMap::new();
        for entry in entries {
            map.insert(entry.logical_path.clone(), entry);
        }
        Self { entries: map }
    }
}

impl From<&[AssetEntry]> for AssetManifest {
    fn from(entries: &[AssetEntry]) -> Self {
        let mut map = BTreeMap::new();
        for entry in entries {
            map.insert(entry.logical_path.clone(), entry.clone());
        }
        Self { entries: map }
    }
}

impl From<AssetManifestLookup<'_>> for String {
    fn from(lookup: AssetManifestLookup<'_>) -> Self {
        lookup
            .manifest
            .entries
            .get(lookup.logical_path)
            .map(|entry| entry.hashed_path.clone())
            .unwrap_or_else(|| lookup.logical_path.to_string())
    }
}

impl From<HtmlDocumentInput<'_>> for PrerenderHtml {
    fn from(input: HtmlDocumentInput<'_>) -> Self {
        let lang = if input.lang.is_empty() {
            String::from("en")
        } else {
            String::from(HtmlEscaped(input.lang))
        };
        let seo_tags = String::from(input.seo);
        let mut out = String::with_capacity(input.body_html.len() + seo_tags.len() + 256);
        let _ = write!(
            out,
            "<!DOCTYPE html>\n<html lang=\"{lang}\">\n<head>\n<meta charset=\"utf-8\">\n"
        );
        out.push_str(&seo_tags);
        for sheet in input.stylesheets {
            let resolved = match input.assets {
                Some(manifest) => String::from(AssetManifestLookup {
                    manifest,
                    logical_path: sheet,
                }),
                None => sheet.clone(),
            };
            let escaped = String::from(HtmlEscaped(&resolved));
            let _ = writeln!(out, "<link rel=\"stylesheet\" href=\"{escaped}\">");
        }
        for script in input.scripts {
            let resolved = match input.assets {
                Some(manifest) => String::from(AssetManifestLookup {
                    manifest,
                    logical_path: script,
                }),
                None => script.clone(),
            };
            let escaped = String::from(HtmlEscaped(&resolved));
            let _ = writeln!(out, "<script type=\"module\" src=\"{escaped}\"></script>");
        }
        out.push_str("</head>\n<body>");
        out.push_str(input.body_html);
        out.push_str("</body>\n</html>");
        Self(out)
    }
}

impl From<PrerenderHtml> for String {
    fn from(html: PrerenderHtml) -> Self {
        html.0
    }
}

impl fmt::Display for PrerenderHtml {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl AsRef<str> for PrerenderHtml {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

fn render_routes(
    mut requests: MessageReader<PrerenderRequest>,
    routes: Query<(
        &PrerenderRoute,
        Option<&PageSeoMetadata>,
        Option<&AssetManifest>,
        Option<&ChildOf>,
    )>,
    manifests: Query<&AssetManifest>,
    mut commands: Commands,
) {
    let default_seo = PageSeoMetadata::default();
    let fallback_manifest = manifests.iter().next();
    for request in requests.read() {
        let Ok((route, seo, direct_manifest, child_of)) = routes.get(request.route) else {
            continue;
        };
        let parent_manifest = child_of.and_then(|parent| manifests.get(parent.parent()).ok());
        let assets = direct_manifest
            .or(parent_manifest)
            .or(fallback_manifest)
            .filter(|manifest| !manifest.entries.is_empty());
        let rendered = PrerenderHtml::from(HtmlDocumentInput {
            lang: &route.lang,
            seo: seo.unwrap_or(&default_seo),
            stylesheets: &route.stylesheets,
            scripts: &route.scripts,
            body_html: &route.body_html,
            assets,
        });
        let html = rendered.0;
        let byte_len = html.len();
        commands.entity(request.route).insert((
            PrerenderedDocument {
                path: route.path.clone(),
                html,
                byte_len,
            },
            PrerenderPendingEmit,
        ));
    }
}

fn emit_completed(
    ready: Populated<(Entity, &PrerenderedDocument), With<PrerenderPendingEmit>>,
    mut completed: MessageWriter<PrerenderCompleted>,
    mut commands: Commands,
) {
    for (route, doc) in &ready {
        completed.write(PrerenderCompleted {
            route,
            path: doc.path.clone(),
            byte_len: doc.byte_len,
        });
        commands.entity(route).remove::<PrerenderPendingEmit>();
    }
}
