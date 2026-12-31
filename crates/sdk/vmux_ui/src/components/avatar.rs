use crate::agent_icon::{AgentIcon, AgentIconVariant, ProviderIconView};
use crate::agent_logo::Logo;
use crate::cn::cn;
use crate::favicon::AgentFavicon;
use dioxus::prelude::*;
use vmux_api::avatar::{AvatarSpec, IdenticonSpec};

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
        let mut random = AvatarRandom::from(avatar_seed.as_str());
        let idx = random.next().unwrap_or(0) as usize % GENERATED_AVATAR_COLORS.len();
        GENERATED_AVATAR_COLORS[idx].to_string()
    } else {
        background
    };
    let generated = GeneratedAvatar::from((avatar_seed.as_str(), background.as_str()));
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
    if let Ok(icon) = AgentIcon::try_from(seed.as_str()) {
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
    let src = Option::from(ProviderThumbnailSource { src, seed: &seed });
    let background = String::from(ProviderThumbnailBackground {
        fallback: &background,
        seed: &seed,
        has_src: src.is_some(),
    });
    let theme_class = if src.as_deref().is_some_and(|source: &str| {
        source.starts_with("https://cdn.agentclientprotocol.com/registry/")
            && source.ends_with(".svg")
    }) {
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

impl From<ProviderThumbnailSource<'_>> for Option<String> {
    fn from(input: ProviderThumbnailSource<'_>) -> Self {
        if let Some(source) = input.src {
            if source.trim().is_empty() {
                return AgentFavicon::from(input.seed).0;
            }
            if source.split_once("://").is_some_and(|(scheme, rest)| {
                !scheme.is_empty()
                    && !matches!(
                        scheme.to_ascii_lowercase().as_str(),
                        "http" | "https" | "ftp" | "file" | "ws" | "wss"
                    )
                    && rest.ends_with("/assets/favicons/acp.svg")
            }) {
                return AgentFavicon::from(input.seed).0.or(Some(source));
            }
            return <&'static Logo>::try_from(source.as_str())
                .ok()
                .map(String::from)
                .or(Some(source));
        }
        AgentFavicon::from(input.seed).0
    }
}

#[component]
pub fn Identicon(seed: String, #[props(default)] alt: String, class: String) -> Element {
    let variant = try_consume_context::<crate::hooks::UiStateBinding<crate::theme::ThemeUiState>>()
        .map(|theme| (theme.state)().project_icon)
        .unwrap_or_default();
    let src = String::from(&IdenticonSpec::from((seed.as_str(), variant)));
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

impl From<ProviderThumbnailBackground<'_>> for String {
    fn from(input: ProviderThumbnailBackground<'_>) -> Self {
        if input.has_src {
            return "transparent".to_string();
        }
        if !input.fallback.trim().is_empty() {
            return input.fallback.to_string();
        }
        AvatarSpec::from(("", input.seed)).color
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

impl From<(&str, &str)> for GeneratedAvatar {
    fn from((seed, shape_color): (&str, &str)) -> Self {
        let mut random = AvatarRandom::from(seed);
        let mut draw = |ceiling: usize| random.next().unwrap_or(0) as usize % ceiling;
        let background_color = GENERATED_AVATAR_COLORS[draw(GENERATED_AVATAR_COLORS.len())];
        let translate_x = 3 + draw(8);
        let translate_y = 3 + draw(8);
        let rotate = draw(360);
        let scale = 100 + draw(21);
        let shape_radius = if draw(2) == 0 { 18 } else { 6 };
        let smiles = draw(2) == 0;
        let eye_spread = draw(5);
        let mouth_spread = draw(4);
        let face_rotate = draw(11) as isize - 5;
        let face_translate_x = if translate_x > 6 {
            translate_x / 2
        } else {
            draw(8)
        };
        let face_translate_y = if translate_y > 6 {
            translate_y / 2
        } else {
            draw(7)
        };
        let mouth_y = 19 + mouth_spread;
        let mouth_path = if smiles {
            format!("M14 {mouth_y} Q18 {} 22 {mouth_y}", mouth_y + 3)
        } else {
            format!("M13 {mouth_y} a1 0.75 0 0 0 10 0")
        };
        let stripped = shape_color.strip_prefix('#').unwrap_or(shape_color);
        let face_color = if stripped.len() == 6
            && stripped.is_ascii()
            && let (Some(r), Some(g), Some(b)) =
                (stripped.get(0..2), stripped.get(2..4), stripped.get(4..6))
            && let (Ok(red), Ok(green), Ok(blue)) = (
                u8::from_str_radix(r, 16),
                u8::from_str_radix(g, 16),
                u8::from_str_radix(b, 16),
            )
            && u32::from(red) * 299 + u32::from(green) * 587 + u32::from(blue) * 114 > 150_000
        {
            "#18181b"
        } else {
            "#fafafa"
        };

        Self {
            background_color,
            shape_color: shape_color.to_string(),
            face_color,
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

impl Iterator for AvatarRandom {
    type Item = u64;

    fn next(&mut self) -> Option<u64> {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        Some(self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::{
        AgentIcon, AgentIconVariant, GeneratedAvatar, ProviderThumbnail,
        ProviderThumbnailBackground, ProviderThumbnailSource,
    };
    use crate::agent_icon::AgentIconDataUri;
    use dioxus::prelude::*;

    #[test]
    fn known_agent_brand_overrides_a_generic_profile_icon() {
        assert_eq!(
            Option::from(ProviderThumbnailSource {
                src: Some("vmux://acp/assets/favicons/acp.svg".into()),
                seed: "codex",
            }),
            Some(AgentIconDataUri::from((AgentIcon::Codex, AgentIconVariant::Color)).0)
        );
        assert_eq!(
            Option::from(ProviderThumbnailSource {
                src: Some("app://acp/assets/favicons/acp.svg".into()),
                seed: "codex",
            }),
            Some(AgentIconDataUri::from((AgentIcon::Codex, AgentIconVariant::Color)).0)
        );
        assert_eq!(
            Option::<String>::from(ProviderThumbnailSource {
                src: Some("custom.svg".into()),
                seed: "custom-agent",
            }),
            Some("custom.svg".into())
        );
        assert_eq!(
            Option::<String>::from(ProviderThumbnailSource {
                src: Some("https://provider.example/claude.svg".into()),
                seed: "claude-acp",
            }),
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
            String::from(ProviderThumbnailBackground {
                fallback: "",
                seed: "hey",
                has_src: true,
            }),
            "transparent"
        );
        assert_eq!(
            String::from(ProviderThumbnailBackground {
                fallback: "#123456",
                seed: "hey",
                has_src: true,
            }),
            "transparent"
        );
    }

    #[test]
    fn generated_avatar_is_stable_for_a_profile() {
        assert_eq!(
            GeneratedAvatar::from(("Personal", "#3b82f6")),
            GeneratedAvatar::from(("Personal", "#3b82f6"))
        );
    }

    #[test]
    fn different_profiles_get_different_faces() {
        assert_ne!(
            GeneratedAvatar::from(("Personal", "#3b82f6")),
            GeneratedAvatar::from(("Work", "#3b82f6"))
        );
    }

    #[test]
    fn face_color_contrasts_with_the_profile_color() {
        assert_eq!(
            GeneratedAvatar::from(("Personal", "#ffffff")).face_color,
            "#18181b"
        );
        assert_eq!(
            GeneratedAvatar::from(("Personal", "#000000")).face_color,
            "#fafafa"
        );
    }
}
