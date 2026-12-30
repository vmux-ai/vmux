use super::{Palette, Rgb, ThemePreset};

const CATPPUCCIN_MOCHA: [[u8; 3]; 8] = [
    [30, 30, 46],
    [205, 214, 244],
    [137, 180, 250],
    [245, 194, 231],
    [249, 226, 175],
    [166, 227, 161],
    [243, 139, 168],
    [148, 226, 213],
];
const CATPPUCCIN_LATTE: [[u8; 3]; 8] = [
    [239, 241, 245],
    [76, 79, 105],
    [30, 102, 245],
    [234, 118, 203],
    [223, 142, 29],
    [64, 160, 43],
    [210, 15, 57],
    [4, 165, 229],
];
const CATPPUCCIN_FRAPPE: [[u8; 3]; 8] = [
    [48, 52, 70],
    [198, 208, 245],
    [140, 170, 238],
    [244, 184, 228],
    [229, 200, 144],
    [166, 209, 137],
    [231, 130, 132],
    [129, 200, 190],
];
const CATPPUCCIN_MACCHIATO: [[u8; 3]; 8] = [
    [36, 39, 58],
    [202, 211, 245],
    [138, 173, 244],
    [245, 189, 230],
    [238, 212, 159],
    [166, 218, 149],
    [237, 135, 150],
    [139, 213, 202],
];
const TOKYO_NIGHT: [[u8; 3]; 8] = [
    [26, 27, 38],
    [192, 202, 245],
    [122, 162, 247],
    [187, 154, 247],
    [224, 175, 104],
    [158, 206, 106],
    [247, 118, 142],
    [125, 207, 255],
];
const DRACULA: [[u8; 3]; 8] = [
    [40, 42, 54],
    [248, 248, 242],
    [189, 147, 249],
    [255, 121, 198],
    [241, 250, 140],
    [80, 250, 123],
    [255, 85, 85],
    [139, 233, 253],
];
const ROSE_PINE: [[u8; 3]; 8] = [
    [25, 23, 36],
    [224, 222, 244],
    [196, 167, 231],
    [235, 111, 146],
    [246, 193, 119],
    [156, 207, 216],
    [235, 111, 146],
    [156, 207, 216],
];
const KANAGAWA: [[u8; 3]; 8] = [
    [31, 31, 40],
    [220, 215, 186],
    [126, 156, 216],
    [149, 127, 184],
    [224, 195, 117],
    [135, 169, 117],
    [231, 115, 118],
    [127, 180, 202],
];
const NORD: [[u8; 3]; 8] = [
    [36, 41, 51],
    [236, 239, 244],
    [136, 192, 208],
    [180, 142, 173],
    [235, 203, 139],
    [163, 190, 140],
    [191, 97, 106],
    [129, 161, 193],
];
const GRUVBOX_DARK: [[u8; 3]; 8] = [
    [40, 40, 40],
    [235, 219, 178],
    [142, 192, 124],
    [211, 134, 155],
    [250, 189, 47],
    [184, 187, 38],
    [251, 73, 52],
    [131, 165, 152],
];
const ONE_DARK: [[u8; 3]; 8] = [
    [40, 44, 52],
    [171, 178, 191],
    [97, 175, 239],
    [198, 120, 221],
    [229, 192, 123],
    [152, 195, 121],
    [224, 108, 117],
    [86, 182, 194],
];
const GITHUB_DARK: [[u8; 3]; 8] = [
    [13, 17, 23],
    [230, 237, 243],
    [88, 166, 255],
    [210, 168, 255],
    [227, 179, 65],
    [86, 211, 100],
    [255, 123, 114],
    [86, 212, 221],
];
const GITHUB_LIGHT: [[u8; 3]; 8] = [
    [255, 255, 255],
    [31, 35, 40],
    [9, 105, 218],
    [130, 80, 223],
    [154, 103, 0],
    [26, 127, 55],
    [207, 34, 46],
    [27, 124, 131],
];
const SOLARIZED_DARK: [[u8; 3]; 8] = [
    [0, 43, 54],
    [147, 161, 161],
    [38, 139, 210],
    [211, 54, 130],
    [181, 137, 0],
    [133, 153, 0],
    [220, 50, 47],
    [42, 161, 152],
];
const SOLARIZED_LIGHT: [[u8; 3]; 8] = [
    [253, 246, 227],
    [101, 123, 131],
    [38, 139, 210],
    [211, 54, 130],
    [181, 137, 0],
    [133, 153, 0],
    [220, 50, 47],
    [42, 161, 152],
];

impl From<ThemePreset> for Palette {
    fn from(preset: ThemePreset) -> Self {
        let colors = match preset {
            ThemePreset::CatppuccinMocha => CATPPUCCIN_MOCHA,
            ThemePreset::CatppuccinLatte => CATPPUCCIN_LATTE,
            ThemePreset::CatppuccinFrappe => CATPPUCCIN_FRAPPE,
            ThemePreset::CatppuccinMacchiato => CATPPUCCIN_MACCHIATO,
            ThemePreset::TokyoNight => TOKYO_NIGHT,
            ThemePreset::Dracula => DRACULA,
            ThemePreset::RosePine => ROSE_PINE,
            ThemePreset::Kanagawa => KANAGAWA,
            ThemePreset::Nord => NORD,
            ThemePreset::GruvboxDark => GRUVBOX_DARK,
            ThemePreset::OneDark => ONE_DARK,
            ThemePreset::GithubDark => GITHUB_DARK,
            ThemePreset::GithubLight => GITHUB_LIGHT,
            ThemePreset::SolarizedDark => SOLARIZED_DARK,
            ThemePreset::SolarizedLight => SOLARIZED_LIGHT,
        };
        let rgb = |c: [u8; 3]| Rgb(c[0], c[1], c[2]);
        let bg = rgb(colors[0]);
        let fg = rgb(colors[1]);
        Self {
            bg,
            fg,
            muted: Rgb::from((bg, fg, 66, 100)),
            header: Rgb::from((bg, fg, 7, 100)),
            surface: Rgb::from((bg, fg, 18, 100)),
            primary: rgb(colors[2]),
            accent: rgb(colors[3]),
            gold: rgb(colors[4]),
            green: rgb(colors[5]),
            red: rgb(colors[6]),
            cyan: rgb(colors[7]),
        }
    }
}
