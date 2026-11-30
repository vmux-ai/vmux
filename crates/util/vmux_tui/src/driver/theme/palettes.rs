use crate::theme::{Palette, ThemePreset};

impl ThemePreset {
    pub fn palette(self) -> Palette {
        match self {
            Self::CatppuccinMocha
            | Self::CatppuccinLatte
            | Self::CatppuccinFrappe
            | Self::CatppuccinMacchiato => self.catppuccin_palette(),
            Self::TokyoNight
            | Self::Dracula
            | Self::RosePine
            | Self::Kanagawa
            | Self::Nord
            | Self::GruvboxDark => self.vivid_palette(),
            Self::OneDark
            | Self::GithubDark
            | Self::GithubLight
            | Self::SolarizedDark
            | Self::SolarizedLight => self.classic_palette(),
        }
    }

    fn catppuccin_palette(self) -> Palette {
        match self {
            Self::CatppuccinMocha => Palette::from_desktop([
                [30, 30, 46],
                [205, 214, 244],
                [137, 180, 250],
                [245, 194, 231],
                [249, 226, 175],
                [166, 227, 161],
                [243, 139, 168],
                [148, 226, 213],
            ]),
            Self::CatppuccinLatte => Palette::from_desktop([
                [239, 241, 245],
                [76, 79, 105],
                [30, 102, 245],
                [234, 118, 203],
                [223, 142, 29],
                [64, 160, 43],
                [210, 15, 57],
                [4, 165, 229],
            ]),
            Self::CatppuccinFrappe => Palette::from_desktop([
                [48, 52, 70],
                [198, 208, 245],
                [140, 170, 238],
                [244, 184, 228],
                [229, 200, 144],
                [166, 209, 137],
                [231, 130, 132],
                [129, 200, 190],
            ]),
            _ => Palette::from_desktop([
                [36, 39, 58],
                [202, 211, 245],
                [138, 173, 244],
                [245, 189, 230],
                [238, 212, 159],
                [166, 218, 149],
                [237, 135, 150],
                [139, 213, 202],
            ]),
        }
    }

    fn vivid_palette(self) -> Palette {
        match self {
            Self::TokyoNight => Palette::from_desktop([
                [26, 27, 38],
                [192, 202, 245],
                [122, 162, 247],
                [187, 154, 247],
                [224, 175, 104],
                [158, 206, 106],
                [247, 118, 142],
                [125, 207, 255],
            ]),
            Self::Dracula => Palette::from_desktop([
                [40, 42, 54],
                [248, 248, 242],
                [189, 147, 249],
                [255, 121, 198],
                [241, 250, 140],
                [80, 250, 123],
                [255, 85, 85],
                [139, 233, 253],
            ]),
            Self::RosePine => Palette::from_desktop([
                [25, 23, 36],
                [224, 222, 244],
                [196, 167, 231],
                [235, 111, 146],
                [246, 193, 119],
                [156, 207, 216],
                [235, 111, 146],
                [156, 207, 216],
            ]),
            Self::Kanagawa => Palette::from_desktop([
                [31, 31, 40],
                [220, 215, 186],
                [126, 156, 216],
                [149, 127, 184],
                [224, 195, 117],
                [135, 169, 117],
                [231, 115, 118],
                [127, 180, 202],
            ]),
            Self::Nord => Palette::from_desktop([
                [46, 52, 64],
                [216, 222, 233],
                [136, 192, 208],
                [180, 142, 173],
                [235, 203, 139],
                [163, 190, 140],
                [191, 97, 106],
                [129, 161, 193],
            ]),
            _ => Palette::from_desktop([
                [40, 40, 40],
                [235, 219, 178],
                [142, 192, 124],
                [211, 134, 155],
                [250, 189, 47],
                [184, 187, 38],
                [251, 73, 52],
                [131, 165, 152],
            ]),
        }
    }

    fn classic_palette(self) -> Palette {
        match self {
            Self::OneDark => Palette::from_desktop([
                [40, 44, 52],
                [171, 178, 191],
                [97, 175, 239],
                [198, 120, 221],
                [229, 192, 123],
                [152, 195, 121],
                [224, 108, 117],
                [86, 182, 194],
            ]),
            Self::GithubDark => Palette::from_desktop([
                [13, 17, 23],
                [230, 237, 243],
                [88, 166, 255],
                [210, 168, 255],
                [227, 179, 65],
                [86, 211, 100],
                [255, 123, 114],
                [86, 212, 221],
            ]),
            Self::GithubLight => Palette::from_desktop([
                [255, 255, 255],
                [31, 35, 40],
                [9, 105, 218],
                [130, 80, 223],
                [154, 103, 0],
                [26, 127, 55],
                [207, 34, 46],
                [27, 124, 131],
            ]),
            Self::SolarizedDark => Palette::from_desktop([
                [0, 43, 54],
                [147, 161, 161],
                [38, 139, 210],
                [211, 54, 130],
                [181, 137, 0],
                [133, 153, 0],
                [220, 50, 47],
                [42, 161, 152],
            ]),
            _ => Palette::from_desktop([
                [253, 246, 227],
                [101, 123, 131],
                [38, 139, 210],
                [211, 54, 130],
                [181, 137, 0],
                [133, 153, 0],
                [220, 50, 47],
                [42, 161, 152],
            ]),
        }
    }
}
