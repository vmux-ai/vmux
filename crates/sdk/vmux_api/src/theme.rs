use std::str::FromStr;

#[vmux_api::contract(Copy, Eq, Default)]
#[serde(rename_all = "kebab-case")]
pub enum ThemePreset {
    #[default]
    Default,
    Paper,
    Latte,
    Sakura,
    Ocean,
    StudioDusk,
}

impl FromStr for ThemePreset {
    type Err = ();

    fn from_str(id: &str) -> Result<Self, Self::Err> {
        match id {
            "default" => Ok(Self::Default),
            "paper" => Ok(Self::Paper),
            "latte" => Ok(Self::Latte),
            "sakura" => Ok(Self::Sakura),
            "ocean" => Ok(Self::Ocean),
            "studio-dusk" => Ok(Self::StudioDusk),
            _ => Err(()),
        }
    }
}

impl ThemePreset {
    pub const ALL: [Self; 6] = [
        Self::Default,
        Self::Paper,
        Self::Latte,
        Self::Sakura,
        Self::Ocean,
        Self::StudioDusk,
    ];
}

impl AsRef<str> for ThemePreset {
    fn as_ref(&self) -> &'static str {
        match self {
            Self::Default => "default",
            Self::Paper => "paper",
            Self::Latte => "latte",
            Self::Sakura => "sakura",
            Self::Ocean => "ocean",
            Self::StudioDusk => "studio-dusk",
        }
    }
}
