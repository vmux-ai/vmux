use super::{AnsiBold, AnsiFgBg, AnsiMuted, AnsiPrimary, Rgb, SurfaceRow, Theme};

#[derive(Clone, Copy, Debug)]
pub struct SpaceHeaderRow<'a>(pub Theme, pub &'a str, pub bool, pub usize);

impl From<SpaceHeaderRow<'_>> for String {
    fn from(SpaceHeaderRow(theme, title, dropdown, width): SpaceHeaderRow<'_>) -> Self {
        let content = if dropdown {
            format!(
                " {} {} {}",
                String::from(AnsiPrimary(theme, "●")),
                String::from(AnsiBold(theme, title)),
                String::from(AnsiMuted(theme, "▾"))
            )
        } else {
            format!(
                " {} {}",
                String::from(AnsiPrimary(theme, "●")),
                String::from(AnsiBold(theme, title))
            )
        };
        String::from(SurfaceRow(theme, &content, width))
    }
}

#[derive(Clone, Copy, Debug)]
pub struct SidebarEdge(pub Theme, pub bool);

impl From<SidebarEdge> for String {
    fn from(SidebarEdge(theme, highlighted): SidebarEdge) -> Self {
        let p = theme.palette;
        let edge_color = match highlighted {
            true => p.gold,
            false => Rgb::from((p.bg, p.fg, 20, 100)),
        };
        String::from(AnsiFgBg(theme, edge_color, p.header, "│"))
    }
}
