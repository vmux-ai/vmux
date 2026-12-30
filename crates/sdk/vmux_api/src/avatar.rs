use base64::Engine;

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct AvatarSpec {
    pub initials: String,
    pub color: String,
}

impl Default for AvatarSpec {
    fn default() -> Self {
        Self {
            initials: "You".into(),
            color: Self::USER_COLOR.into(),
        }
    }
}

impl From<&str> for AvatarSpec {
    fn from(name: &str) -> Self {
        Self {
            initials: String::from(AvatarInitials(name)),
            color: Self::USER_COLOR.into(),
        }
    }
}

impl From<(&str, &str)> for AvatarSpec {
    fn from((name, seed): (&str, &str)) -> Self {
        Self {
            initials: String::from(AvatarInitials(name)),
            color: Self::agent_color(seed),
        }
    }
}

impl AvatarSpec {
    const USER_COLOR: &'static str = "#3b82f6";
    pub const PALETTE: [&'static str; 8] = [
        "#ef4444", "#f97316", "#eab308", "#22c55e", "#14b8a6", "#3b82f6", "#8b5cf6", "#ec4899",
    ];

    pub fn agent_color(segment: &str) -> String {
        let lower = segment.to_ascii_lowercase();
        if lower.contains("claude") {
            return "#d97757".to_string();
        }
        if lower.contains("codex") {
            return "#10a37f".to_string();
        }
        if lower.contains("mistral") || lower.contains("vibe") {
            return "#ff7000".to_string();
        }
        let mut hash: u64 = 0xcbf29ce484222325;
        for byte in segment.as_bytes() {
            hash ^= *byte as u64;
            hash = hash.wrapping_mul(0x100000001b3);
        }
        Self::PALETTE[(hash % Self::PALETTE.len() as u64) as usize].to_string()
    }
}

struct AvatarInitials<'a>(&'a str);

impl From<AvatarInitials<'_>> for String {
    fn from(input: AvatarInitials<'_>) -> Self {
        let initials: Self = input
            .0
            .split(|character: char| !character.is_alphanumeric())
            .filter(|word| !word.is_empty())
            .take(2)
            .filter_map(|word| word.chars().next())
            .map(|character| character.to_ascii_uppercase())
            .collect();
        if initials.is_empty() {
            "?".to_string()
        } else {
            initials
        }
    }
}

#[vmux_api::contract(Copy, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum IdenticonVariant {
    #[default]
    Marble,
    Pixel,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IdenticonSpec {
    pub background: &'static str,
    pub bar: IdenticonShape,
    pub circle: IdenticonShape,
    pub line: IdenticonShape,
    pub variant: IdenticonVariant,
    hash: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IdenticonShape {
    pub color: &'static str,
    pub translate_x: i32,
    pub translate_y: i32,
    pub rotate: u32,
    pub square: bool,
}

impl From<&str> for IdenticonSpec {
    fn from(seed: &str) -> Self {
        Self::from((seed, IdenticonVariant::Marble))
    }
}

impl From<(&str, IdenticonVariant)> for IdenticonSpec {
    fn from((seed, variant): (&str, IdenticonVariant)) -> Self {
        let hash = IdenticonHash::from(seed).0;
        let colors = Self::PALETTES[(hash % Self::PALETTES.len() as u64) as usize];
        let shape = |index: u32| {
            let scaled = hash * u64::from(index + 1);
            let range = (23 - index as i32) as u64;
            let raw_x = (scaled % range) as i32;
            let translate_x = if (scaled / 10 % 10).is_multiple_of(2) {
                -raw_x
            } else {
                raw_x
            };
            let raw_y = (scaled % range) as i32;
            let translate_y = if (scaled / 100 % 10).is_multiple_of(2) {
                -raw_y
            } else {
                raw_y
            };
            IdenticonShape {
                color: colors[((hash + u64::from(index)) % colors.len() as u64) as usize],
                translate_x,
                translate_y,
                rotate: (scaled % 360) as u32,
                square: (hash / 100 % 10).is_multiple_of(2),
            }
        };
        Self {
            background: shape(0).color,
            bar: shape(1),
            circle: shape(2),
            line: shape(3),
            variant,
            hash,
        }
    }
}

impl IdenticonSpec {
    const PALETTES: [[&'static str; 5]; 6] = [
        ["#fff1f2", "#e14968", "#fb7185", "#be185d", "#fecdd3"],
        ["#fff7ed", "#d97706", "#f59e0b", "#b45309", "#fde68a"],
        ["#f0fdfa", "#0d9488", "#2dd4bf", "#0f766e", "#99f6e4"],
        ["#f0f9ff", "#0284c7", "#38bdf8", "#0369a1", "#bae6fd"],
        ["#eef2ff", "#4f46e5", "#818cf8", "#4338ca", "#c7d2fe"],
        ["#f5f3ff", "#7c3aed", "#a78bfa", "#6d28d9", "#ddd6fe"],
    ];

    const ACCENT_RGB: [[f32; 3]; 6] = [
        [0.882, 0.286, 0.408],
        [0.851, 0.467, 0.024],
        [0.051, 0.580, 0.533],
        [0.008, 0.518, 0.780],
        [0.310, 0.275, 0.898],
        [0.486, 0.227, 0.929],
    ];
}

impl From<&IdenticonSpec> for [f32; 3] {
    fn from(spec: &IdenticonSpec) -> Self {
        IdenticonSpec::ACCENT_RGB[(spec.hash % IdenticonSpec::ACCENT_RGB.len() as u64) as usize]
    }
}

impl From<&IdenticonSpec> for String {
    fn from(spec: &IdenticonSpec) -> Self {
        let svg = match spec.variant {
            IdenticonVariant::Marble => format!(
                r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 80 80"><defs><clipPath id="avatar"><rect width="80" height="80" rx="18"/></clipPath><filter id="blur"><feGaussianBlur stdDeviation="10"/></filter></defs><g clip-path="url(#avatar)"><rect width="80" height="80" fill="{}"/><g filter="url(#blur)"><circle cx="18" cy="18" r="42" fill="{}" transform="translate({} {})"/><circle cx="66" cy="22" r="38" fill="{}" transform="translate({} {})"/><circle cx="40" cy="72" r="44" fill="{}" transform="translate({} {})"/></g></g></svg>"#,
                spec.background,
                spec.bar.color,
                spec.bar.translate_x,
                spec.bar.translate_y,
                spec.circle.color,
                spec.circle.translate_x,
                spec.circle.translate_y,
                spec.line.color,
                spec.line.translate_x,
                spec.line.translate_y,
            ),
            IdenticonVariant::Pixel => {
                let hash = spec.hash;
                let colors = [spec.bar.color, spec.circle.color, spec.line.color];
                let mut cells = Self::new();
                for row in 0..5u32 {
                    for column in 0..3u32 {
                        let index = row * 3 + column;
                        if hash.rotate_left((index * 7) % 64) & 1 != 1 {
                            continue;
                        }
                        let color = colors[((row + column) as usize) % colors.len()];
                        let x = column * 16;
                        let y = row * 16;
                        cells.push_str(&format!(
                            r#"<rect x="{x}" y="{y}" width="16" height="16" fill="{color}"/>"#
                        ));
                        let mirror = 64 - x;
                        if mirror != x {
                            cells.push_str(&format!(
                                r#"<rect x="{mirror}" y="{y}" width="16" height="16" fill="{color}"/>"#
                            ));
                        }
                    }
                }
                format!(
                    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 80 80"><defs><clipPath id="avatar"><rect width="80" height="80" rx="18"/></clipPath></defs><g clip-path="url(#avatar)"><rect width="80" height="80" fill="{}"/>{cells}</g></svg>"#,
                    spec.background,
                )
            }
        };
        format!(
            "data:image/svg+xml;base64,{}",
            base64::engine::general_purpose::STANDARD.encode(svg)
        )
    }
}

#[derive(Clone, Copy)]
struct IdenticonHash(u64);

impl From<&str> for IdenticonHash {
    fn from(seed: &str) -> Self {
        let mut hash = 0i32;
        for character in seed.encode_utf16() {
            hash = hash
                .wrapping_shl(5)
                .wrapping_sub(hash)
                .wrapping_add(i32::from(character));
        }
        Self(u64::from(hash.unsigned_abs()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn built_in_agents_keep_their_brand_colours() {
        assert_eq!(AvatarSpec::agent_color("claude"), "#d97757");
        assert_eq!(AvatarSpec::agent_color("Claude Agent"), "#d97757");
        assert_eq!(AvatarSpec::agent_color("codex"), "#10a37f");
        assert_eq!(AvatarSpec::agent_color("codex-acp"), "#10a37f");
        assert_eq!(AvatarSpec::agent_color("vibe"), "#ff7000");
        assert_eq!(AvatarSpec::agent_color("mistral"), "#ff7000");
        assert_eq!(AvatarSpec::agent_color("Mistral Vibe"), "#ff7000");
    }

    #[test]
    fn a_registry_agent_hashes_to_a_stable_palette_colour() {
        let first = AvatarSpec::agent_color("some-acp-agent");
        assert_eq!(first, AvatarSpec::agent_color("some-acp-agent"));
        assert_ne!(first, AvatarSpec::agent_color("another-acp-agent"));
        assert!(AvatarSpec::PALETTE.contains(&first.as_str()));
    }

    #[test]
    fn identicon_is_stable_for_one_project_identity() {
        assert_eq!(
            IdenticonSpec::from("vmux://projects/github.com/vmux-ai/vmux"),
            IdenticonSpec::from("vmux://projects/github.com/vmux-ai/vmux")
        );
        assert_ne!(
            IdenticonSpec::from("vmux://projects/github.com/vmux-ai/vmux"),
            IdenticonSpec::from("vmux://projects/gitlab.com/vmux-ai/vmux")
        );
    }

    #[test]
    fn identicon_favicon_is_an_svg_data_url() {
        assert!(
            String::from(&IdenticonSpec::from(
                "vmux://projects/github.com/vmux-ai/vmux"
            ))
            .starts_with("data:image/svg+xml;base64,")
        );
    }

    #[test]
    fn identicon_variants_are_distinct_and_stable() {
        let seed = "vmux://projects/github.com/vmux-ai/vmux";
        let marble = String::from(&IdenticonSpec::from((seed, IdenticonVariant::Marble)));
        let pixel = String::from(&IdenticonSpec::from((seed, IdenticonVariant::Pixel)));

        assert_ne!(marble, pixel);
        assert_eq!(
            pixel,
            String::from(&IdenticonSpec::from((seed, IdenticonVariant::Pixel)))
        );
    }

    #[test]
    fn identicon_accent_rgb_aligns_with_palette_index() {
        let seed = "session-ecs-layout";
        let rgb = <[f32; 3]>::from(&IdenticonSpec::from(seed));
        assert_eq!(rgb, <[f32; 3]>::from(&IdenticonSpec::from(seed)));
        assert!(rgb.iter().all(|c| (0.0..=1.0).contains(c)));
        assert!(IdenticonSpec::ACCENT_RGB.contains(&rgb));
    }
}
