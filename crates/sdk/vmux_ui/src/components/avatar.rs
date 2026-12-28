use crate::agent_icon::{AgentIcon, AgentIconVariant, ProviderIconView};
use crate::cn::cn;
use crate::favicon::FaviconSource;
use dioxus::prelude::*;
use vmux_api::avatar::IdenticonSpec;

const AVATAR: &str = "inline-flex shrink-0 items-center justify-center overflow-hidden rounded-full bg-[var(--avatar-background)] font-semibold text-white";
const PROVIDER_THUMBNAIL: &str = "[&_img]:size-3/4 [&_img]:object-contain";
const PROVIDER_MONO_REGISTRY: &str = "[&_img]:dark:invert";
const GENERATED_AVATAR_COLORS: [&str; 6] = [
    "#fda4af", "#fdba74", "#fde68a", "#86efac", "#67e8f9", "#c4b5fd",
];

#[component]
pub fn Avatar(
    src: Option<String>,
    seed: String,
    background: String,
    #[props(default)] alt: String,
    #[props(default)] class: String,
) -> Element {
    let class = cn([AVATAR, class.as_str()]);
    let avatar_seed = if seed.trim().is_empty() { &alt } else { &seed };
    let background = if src.is_some() && background.trim().is_empty() {
        "transparent".to_string()
    } else if background.trim().is_empty() {
        GeneratedAvatar::profile_color(avatar_seed).to_string()
    } else {
        background
    };
    let generated = GeneratedAvatar::generate(avatar_seed, &background);
    rsx! {
        div {
            class,
            style: "--avatar-background:{background}",
            if let Some(src) = src {
                img { class: "size-full object-cover", src, alt }
            } else {
                svg {
                    class: "size-full",
                    view_box: "0 0 36 36",
                    role: "img",
                    title { "{alt}" }
                    rect { width: "36", height: "36", fill: generated.background_color }
                    rect {
                        width: "36",
                        height: "36",
                        rx: generated.shape_radius,
                        fill: generated.shape_color,
                        transform: generated.shape_transform,
                    }
                    g { transform: generated.face_transform,
                        if generated.smiles {
                            path {
                                d: generated.mouth_path,
                                fill: "none",
                                stroke: generated.face_color,
                                stroke_width: "1.5",
                                stroke_linecap: "round",
                            }
                        } else {
                            path { d: generated.mouth_path, fill: generated.face_color }
                        }
                        rect {
                            x: generated.left_eye_x,
                            y: "14",
                            width: "1.75",
                            height: "2.25",
                            rx: "1",
                            fill: generated.face_color,
                        }
                        rect {
                            x: generated.right_eye_x,
                            y: "14",
                            width: "1.75",
                            height: "2.25",
                            rx: "1",
                            fill: generated.face_color,
                        }
                    }
                }
            }
        }
    }
}

#[component]
pub fn ProviderThumbnail(
    src: Option<String>,
    seed: String,
    background: String,
    #[props(default)] alt: String,
    #[props(default)] class: String,
    #[props(default)] inverted: bool,
) -> Element {
    if let Some(icon) = AgentIcon::from_id(&seed) {
        let class = cn([
            "inline-flex shrink-0 items-center justify-center overflow-hidden rounded-full text-foreground",
            class.as_str(),
        ]);
        return rsx! {
            div { class,
                ProviderIconView {
                    icon,
                    variant: AgentIconVariant::Color,
                    class: "size-3/4".to_string(),
                }
            }
        };
    }
    let src = ProviderThumbnailSource { src, seed: &seed }.resolve();
    let background = ProviderThumbnailBackground {
        fallback: &background,
        seed: &seed,
        has_src: src.is_some(),
    }
    .resolve();
    let theme_class = if src.as_deref().is_some_and(FaviconSource::is_theme_icon) {
        if inverted {
            "[&_img]:invert dark:[&_img]:invert-0"
        } else {
            PROVIDER_MONO_REGISTRY
        }
    } else {
        ""
    };
    let class = cn([PROVIDER_THUMBNAIL, theme_class, class.as_str()]);
    rsx! {
        Avatar { src, seed, background, alt, class }
    }
}

struct ProviderThumbnailSource<'a> {
    src: Option<String>,
    seed: &'a str,
}

impl ProviderThumbnailSource<'_> {
    fn resolve(self) -> Option<String> {
        if let Some(source) = self.src {
            if source.trim().is_empty() {
                return FaviconSource::agent(self.seed);
            }
            if source.split_once("://").is_some_and(|(scheme, rest)| {
                !scheme.is_empty()
                    && !matches!(
                        scheme.to_ascii_lowercase().as_str(),
                        "http" | "https" | "ftp" | "file" | "ws" | "wss"
                    )
                    && rest.ends_with("/assets/favicons/acp.svg")
            }) {
                return FaviconSource::agent(self.seed).or(Some(source));
            }
            return FaviconSource::registry(&source).or(Some(source));
        }
        FaviconSource::agent(self.seed)
    }
}

#[component]
pub fn Identicon(seed: String, #[props(default)] alt: String, class: String) -> Element {
    let variant = try_consume_context::<crate::hooks::UiStateBinding<crate::theme::ThemeUiState>>()
        .map(|theme| (theme.state)().project_icon)
        .unwrap_or_default();
    let src = IdenticonSpec::favicon_with_variant(&seed, variant);
    rsx! {
        img {
            class,
            src,
            alt,
        }
    }
}

#[component]
pub fn IdentityOrb(seed: String, #[props(default)] alt: String, class: String) -> Element {
    rsx! {
        Identicon {
            seed,
            alt,
            class: cn([class.as_str(), "shrink-0 rounded-full"]),
        }
    }
}

struct ProviderThumbnailBackground<'a> {
    fallback: &'a str,
    seed: &'a str,
    has_src: bool,
}

impl ProviderThumbnailBackground<'_> {
    fn resolve(self) -> String {
        if self.has_src {
            return "transparent".to_string();
        }
        if !self.fallback.trim().is_empty() {
            return self.fallback.to_string();
        }
        vmux_api::avatar::AvatarSpec::agent_color(self.seed)
    }
}

#[derive(Debug, PartialEq)]
struct GeneratedAvatar {
    background_color: &'static str,
    shape_color: String,
    face_color: &'static str,
    shape_radius: usize,
    shape_transform: String,
    face_transform: String,
    smiles: bool,
    mouth_path: String,
    left_eye_x: usize,
    right_eye_x: usize,
}

impl GeneratedAvatar {
    fn profile_color(seed: &str) -> &'static str {
        let mut random = AvatarRandom::from(seed);
        GENERATED_AVATAR_COLORS[random.below(GENERATED_AVATAR_COLORS.len())]
    }

    fn generate(seed: &str, shape_color: &str) -> Self {
        let mut random = AvatarRandom::from(seed);
        let background_color = GENERATED_AVATAR_COLORS[random.below(GENERATED_AVATAR_COLORS.len())];
        let translate_x = 3 + random.below(8);
        let translate_y = 3 + random.below(8);
        let rotate = random.below(360);
        let scale = 100 + random.below(21);
        let shape_radius = if random.yes() { 18 } else { 6 };
        let smiles = random.yes();
        let eye_spread = random.below(5);
        let mouth_spread = random.below(4);
        let face_rotate = random.below(11) as isize - 5;
        let face_translate_x = if translate_x > 6 {
            translate_x / 2
        } else {
            random.below(8)
        };
        let face_translate_y = if translate_y > 6 {
            translate_y / 2
        } else {
            random.below(7)
        };
        let mouth_y = 19 + mouth_spread;
        let mouth_path = if smiles {
            format!("M14 {mouth_y} Q18 {} 22 {mouth_y}", mouth_y + 3)
        } else {
            format!("M13 {mouth_y} a1 0.75 0 0 0 10 0")
        };

        Self {
            background_color,
            shape_color: shape_color.to_string(),
            face_color: Self::contrast_color(shape_color),
            shape_radius,
            shape_transform: format!(
                "translate({translate_x} {translate_y}) rotate({rotate} 18 18) scale({}.{:02})",
                scale / 100,
                scale % 100
            ),
            face_transform: format!(
                "translate({face_translate_x} {face_translate_y}) rotate({face_rotate} 18 18)"
            ),
            smiles,
            mouth_path,
            left_eye_x: 14 - eye_spread,
            right_eye_x: 20 + eye_spread,
        }
    }

    fn contrast_color(color: &str) -> &'static str {
        let value = color.strip_prefix('#').unwrap_or(color);
        if value.len() != 6 || !value.is_ascii() {
            return "#fafafa";
        }
        let (Some(r), Some(g), Some(b)) = (value.get(0..2), value.get(2..4), value.get(4..6))
        else {
            return "#fafafa";
        };
        let (Ok(red), Ok(green), Ok(blue)) = (
            u8::from_str_radix(r, 16),
            u8::from_str_radix(g, 16),
            u8::from_str_radix(b, 16),
        ) else {
            return "#fafafa";
        };
        let luminance = u32::from(red) * 299 + u32::from(green) * 587 + u32::from(blue) * 114;
        if luminance > 150_000 {
            "#18181b"
        } else {
            "#fafafa"
        }
    }
}

struct AvatarRandom(u64);

impl From<&str> for AvatarRandom {
    fn from(seed: &str) -> Self {
        let mut hash = 0xcbf29ce484222325u64;
        for byte in seed.as_bytes() {
            hash ^= u64::from(*byte);
            hash = hash.wrapping_mul(0x100000001b3);
        }
        Self(hash)
    }
}

impl AvatarRandom {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, ceiling: usize) -> usize {
        self.next() as usize % ceiling
    }

    fn yes(&mut self) -> bool {
        self.below(2) == 0
    }
}

#[cfg(test)]
mod tests {
    use super::{
        AgentIcon, AgentIconVariant, GeneratedAvatar, ProviderThumbnail,
        ProviderThumbnailBackground, ProviderThumbnailSource,
    };
    use dioxus::prelude::*;

    #[test]
    fn known_agent_brand_overrides_a_generic_profile_icon() {
        assert_eq!(
            ProviderThumbnailSource {
                src: Some("vmux://acp/assets/favicons/acp.svg".into()),
                seed: "codex",
            }
            .resolve(),
            Some(AgentIcon::Codex.data_uri(AgentIconVariant::Color))
        );
        assert_eq!(
            ProviderThumbnailSource {
                src: Some("app://acp/assets/favicons/acp.svg".into()),
                seed: "codex",
            }
            .resolve(),
            Some(AgentIcon::Codex.data_uri(AgentIconVariant::Color))
        );
        assert_eq!(
            ProviderThumbnailSource {
                src: Some("custom.svg".into()),
                seed: "custom-agent",
            }
            .resolve(),
            Some("custom.svg".into())
        );
        assert_eq!(
            ProviderThumbnailSource {
                src: Some("https://provider.example/claude.svg".into()),
                seed: "claude-acp",
            }
            .resolve(),
            Some("https://provider.example/claude.svg".into())
        );
    }

    #[test]
    fn provider_thumbnail_renders_inline_component_icons_and_inverts_unlisted_registry_svgs() {
        let gemini_html = dioxus_ssr::render_element(rsx! {
            ProviderThumbnail {
                src: Some("https://cdn.agentclientprotocol.com/registry/v1/latest/gemini.svg".into()),
                seed: "gemini".to_string(),
                background: String::new(),
                alt: "Gemini CLI".to_string(),
                class: "size-7".to_string(),
            }
        });
        assert!(gemini_html.contains("<svg"), "{gemini_html}");
        assert!(gemini_html.contains("Gemini"), "{gemini_html}");
        assert!(
            !gemini_html.contains("cdn.agentclientprotocol.com"),
            "{gemini_html}"
        );

        let unlisted_html = dioxus_ssr::render_element(rsx! {
            ProviderThumbnail {
                src: Some("https://cdn.agentclientprotocol.com/registry/v1/latest/unlisted-agent.svg".into()),
                seed: "unlisted-agent".to_string(),
                background: String::new(),
                alt: "Unlisted".to_string(),
                class: "size-7".to_string(),
            }
        });
        assert!(unlisted_html.contains("dark:invert"), "{unlisted_html}");
        assert!(
            unlisted_html.contains("unlisted-agent.svg"),
            "{unlisted_html}"
        );
    }

    #[test]
    fn provider_thumbnail_does_not_add_a_surface_behind_logos() {
        assert_eq!(
            ProviderThumbnailBackground {
                fallback: "",
                seed: "hey",
                has_src: true,
            }
            .resolve(),
            "transparent"
        );
        assert_eq!(
            ProviderThumbnailBackground {
                fallback: "#123456",
                seed: "hey",
                has_src: true,
            }
            .resolve(),
            "transparent"
        );
    }

    #[test]
    fn generated_avatar_is_stable_for_a_profile() {
        assert_eq!(
            GeneratedAvatar::generate("Personal", "#3b82f6"),
            GeneratedAvatar::generate("Personal", "#3b82f6")
        );
    }

    #[test]
    fn different_profiles_get_different_faces() {
        assert_ne!(
            GeneratedAvatar::generate("Personal", "#3b82f6"),
            GeneratedAvatar::generate("Work", "#3b82f6")
        );
    }

    #[test]
    fn face_color_contrasts_with_the_profile_color() {
        assert_eq!(GeneratedAvatar::contrast_color("#ffffff"), "#18181b");
        assert_eq!(GeneratedAvatar::contrast_color("#000000"), "#fafafa");
    }
}
