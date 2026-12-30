use vmux_ui::agent_accent::AgentAccent;

#[derive(Clone, PartialEq)]
pub struct Accent {
    pub css: String,
    pub rgb: String,
}

impl From<(&str, &str)> for Accent {
    fn from((profile_color, agent): (&str, &str)) -> Self {
        let fallback_rgb = AgentAccent::for_agent(agent).rain_rgb;
        let channels = profile_color.strip_prefix('#').and_then(|hex| {
            if hex.len() != 6 || !hex.bytes().all(|byte| byte.is_ascii_hexdigit()) {
                return None;
            }
            Some((
                u8::from_str_radix(hex.get(0..2)?, 16).ok()?,
                u8::from_str_radix(hex.get(2..4)?, 16).ok()?,
                u8::from_str_radix(hex.get(4..6)?, 16).ok()?,
            ))
        });
        let Some((red, green, blue)) = channels else {
            return Accent {
                css: format!("rgb({fallback_rgb})"),
                rgb: fallback_rgb.to_string(),
            };
        };
        Accent {
            css: profile_color.to_string(),
            rgb: format!("{red} {green} {blue}"),
        }
    }
}
