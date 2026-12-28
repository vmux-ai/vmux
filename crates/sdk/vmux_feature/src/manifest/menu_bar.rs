use serde::{Deserialize, Serialize};

use super::ManifestError;

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub enum MenuBarSection {
    App {
        items: Vec<MenuBarItem>,
    },
    StandardEdit {
        label: String,
        #[serde(default)]
        label_id: Option<String>,
    },
    Submenu {
        label: String,
        #[serde(default)]
        label_id: Option<String>,
        items: Vec<MenuBarItem>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub enum MenuBarLeaf {
    Command(String),
    Separator,
    Predefined(MenuBarPredefined),
    CloseApp,
    QuitApp,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub enum MenuBarItem {
    Command(String),
    Separator,
    Predefined(MenuBarPredefined),
    Submenu {
        label: String,
        #[serde(default)]
        label_id: Option<String>,
        items: Vec<MenuBarLeaf>,
    },
    CloseApp,
    QuitApp,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Deserialize, Serialize)]
pub enum MenuBarPredefined {
    About,
    Services,
    Hide,
    HideOthers,
    ShowAll,
    Minimize,
    Zoom,
    FullScreen,
    BringAllToFront,
}

struct ValidMenuBarLabel;

impl TryFrom<(&str, Option<&str>)> for ValidMenuBarLabel {
    type Error = ManifestError;

    fn try_from((label, label_id): (&str, Option<&str>)) -> Result<Self, Self::Error> {
        if label.trim().is_empty() {
            return Err(ManifestError::ValidationFailed(
                "menu_bar submenu requires a non-empty label".into(),
            ));
        }
        if let Some(id) = label_id
            && id.trim().is_empty()
        {
            return Err(ManifestError::ValidationFailed(
                "menu_bar submenu label_id must not be empty".into(),
            ));
        }
        Ok(Self)
    }
}

struct ValidMenuBarLeaf;

impl TryFrom<&MenuBarLeaf> for ValidMenuBarLeaf {
    type Error = ManifestError;

    fn try_from(item: &MenuBarLeaf) -> Result<Self, Self::Error> {
        if let MenuBarLeaf::Command(id) = item
            && id.trim().is_empty()
        {
            return Err(ManifestError::ValidationFailed(
                "menu_bar command item requires a non-empty command id".into(),
            ));
        }
        Ok(Self)
    }
}

struct ValidMenuBarItem;

impl TryFrom<&MenuBarItem> for ValidMenuBarItem {
    type Error = ManifestError;

    fn try_from(item: &MenuBarItem) -> Result<Self, Self::Error> {
        match item {
            MenuBarItem::Command(id) => {
                if id.trim().is_empty() {
                    return Err(ManifestError::ValidationFailed(
                        "menu_bar command item requires a non-empty command id".into(),
                    ));
                }
            }
            MenuBarItem::Submenu {
                label,
                label_id,
                items,
            } => {
                ValidMenuBarLabel::try_from((label.as_str(), label_id.as_deref()))?;
                for leaf in items {
                    ValidMenuBarLeaf::try_from(leaf)?;
                }
            }
            MenuBarItem::Separator
            | MenuBarItem::Predefined(_)
            | MenuBarItem::CloseApp
            | MenuBarItem::QuitApp => {}
        }
        Ok(Self)
    }
}

pub(super) struct ValidMenuBarSection;

impl TryFrom<&MenuBarSection> for ValidMenuBarSection {
    type Error = ManifestError;

    fn try_from(section: &MenuBarSection) -> Result<Self, Self::Error> {
        match section {
            MenuBarSection::App { items } => {
                for item in items {
                    ValidMenuBarItem::try_from(item)?;
                }
            }
            MenuBarSection::StandardEdit { label, label_id } => {
                ValidMenuBarLabel::try_from((label.as_str(), label_id.as_deref()))?;
            }
            MenuBarSection::Submenu {
                label,
                label_id,
                items,
            } => {
                ValidMenuBarLabel::try_from((label.as_str(), label_id.as_deref()))?;
                for item in items {
                    ValidMenuBarItem::try_from(item)?;
                }
            }
        }
        Ok(Self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::manifest::FeatureManifest;

    #[test]
    fn parses_valid_menu_bar_declarations() {
        let manifest = FeatureManifest::try_parse(
            r#"(
                menu_bar: [
                    App(
                        items: [
                            Predefined(About),
                            Separator,
                            Command("open_settings"),
                            Separator,
                            Predefined(Services),
                            Predefined(Hide),
                            Predefined(HideOthers),
                            Predefined(ShowAll),
                            Separator,
                            CloseApp,
                            QuitApp,
                        ],
                    ),
                    Submenu(
                        label: "File",
                        label_id: "menu-file",
                        items: [
                            Command("open_in_new_tab"),
                            Submenu(
                                label: "More",
                                items: [Command("new_window")],
                            ),
                        ],
                    ),
                    StandardEdit(label: "Edit", label_id: "menu-edit"),
                    Submenu(
                        label: "Window",
                        label_id: "menu-window",
                        items: [
                            Predefined(Minimize),
                            Predefined(Zoom),
                            Predefined(FullScreen),
                            Predefined(BringAllToFront),
                        ],
                    ),
                ],
            )"#,
        )
        .unwrap();

        assert_eq!(manifest.menu_bar.len(), 4);
        assert!(matches!(manifest.menu_bar[0], MenuBarSection::App { .. }));
        assert!(matches!(
            manifest.menu_bar[1],
            MenuBarSection::Submenu { ref label, .. } if label == "File"
        ));
        assert!(matches!(
            manifest.menu_bar[2],
            MenuBarSection::StandardEdit { ref label, .. } if label == "Edit"
        ));
    }

    #[test]
    fn rejects_invalid_menu_bar_declarations() {
        for invalid in [
            r#"(menu_bar: [Submenu(label: "   ", items: [])])"#,
            r#"(menu_bar: [Submenu(label: "File", label_id: " ", items: [])])"#,
            r#"(menu_bar: [StandardEdit(label: "", label_id: "menu-edit")])"#,
            r#"(menu_bar: [App(items: [Command("")])])"#,
            r#"(menu_bar: [Submenu(label: "File", items: [Submenu(label: "", items: [])])])"#,
            r#"(menu_bar: [Submenu(label: "File", items: [Submenu(label: "More", items: [Command(" ")])])])"#,
        ] {
            assert!(FeatureManifest::try_parse(invalid).is_err(), "{invalid}");
        }
    }
}
