use super::item_rows::PaletteItemRows;
use super::{PaletteRow, PaletteRowKind, PaletteRowsSnapshot};
use vmux_api::command_bar::{CommandBarPickRow, CommandBarResultItem, PathEntry};
use vmux_ui::i18n::{TranslationValue, translate_with};

pub(super) struct PaletteFileRows<'a>(#[allow(dead_code)] &'a PaletteRowsSnapshot);

impl PaletteFileRows<'_> {
    pub(super) fn file_row(entry: &PathEntry) -> PaletteRow {
        let title = entry
            .full_path
            .trim_end_matches('/')
            .rsplit('/')
            .next()
            .unwrap_or(&entry.full_path)
            .to_string();
        let shown = if entry.project.is_empty() {
            entry.full_path.as_str()
        } else {
            entry.name.as_str()
        };
        let subtitle = shown
            .trim_end_matches('/')
            .rsplit_once('/')
            .map(|(dir, _)| dir.to_string())
            .unwrap_or_default();
        let trailing = if entry.is_dir {
            String::new()
        } else {
            "\u{21b5}".to_string()
        };
        let display = CommandBarResultItem {
            title,
            subtitle,
            badge: entry.project.clone(),
            file_path: entry.full_path.clone(),
            directory: entry.is_dir,
            trailing,
            ..Default::default()
        };
        PaletteRow {
            kind: PaletteRowKind::File,
            display,
            ..Default::default()
        }
    }

    pub(super) fn slash_row(name: String, hint: String) -> PaletteRow {
        let display = CommandBarResultItem {
            leading: "/".to_string(),
            title: name.clone(),
            subtitle: hint,
            trailing: "\u{21b5}".to_string(),
            ..Default::default()
        };
        PaletteRow {
            kind: PaletteRowKind::Slash,
            display,
            slash_name: name,
            ..Default::default()
        }
    }

    pub(super) fn more_matches_row(shown: usize, total: usize) -> PaletteRow {
        PaletteRow {
            kind: PaletteRowKind::Disabled,
            display: CommandBarResultItem {
                leading: "+".to_string(),
                title: translate_with(
                    "command-more-matches",
                    &[
                        ("shown", TranslationValue::Number(shown as i64)),
                        ("total", TranslationValue::Number(total as i64)),
                    ],
                ),
                disabled: true,
                ..Default::default()
            },
            ..Default::default()
        }
    }

    pub(super) fn picker_rows(
        typed: bool,
        picks: &[CommandBarPickRow],
        query: &str,
    ) -> Vec<PaletteRow> {
        if typed {
            return Vec::new();
        }
        let needle = query.trim().to_lowercase();
        let mut rows = Vec::with_capacity(picks.len());
        for row in picks {
            if !needle.is_empty() && !row.label.to_lowercase().contains(&needle) {
                continue;
            }
            rows.push(PaletteItemRows::pick_row(
                row.label.clone(),
                row.pick.clone(),
            ));
        }
        rows
    }
}
