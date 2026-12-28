#![allow(non_snake_case)]

use bevy_app::App;
use bevy_ecs::prelude::With;
use dioxus::prelude::*;
use vmux_ecs::{PagePresented, UiSurface};
use vmux_sdk::tui::prelude::*;
use vmux_sdk::tui::{CellGrid, CellGridSvg, GridLayout, TerminalOptions, ThemePreset, TuiSession};

fn main() {
    let headless = std::env::var_os("VMUX_EXAMPLE_HEADLESS").is_some();
    let emit_svg = std::env::var_os("VMUX_EXAMPLE_SVG").is_some();
    let mut app = App::new();
    if headless {
        app.add_plugins(TuiPlugin::headless(100, 26));
    } else {
        app.add_plugins(TuiPlugin::interactive(TerminalOptions::default()));
    }
    app.world_mut().spawn((
        UiSurface::new("vmux://example/diff", "Diff Table", &[]),
        PagePresented,
        TuiPage::new(DiffTableApp),
    ));
    if headless {
        for _ in 0..3 {
            app.update();
        }
        let world = app.world_mut();
        let grid = world
            .query_filtered::<&CellGrid, With<TuiSession>>()
            .single(world)
            .expect("headless grid");
        if emit_svg {
            println!(
                "{}",
                String::from(CellGridSvg {
                    grid,
                    title: "vmux tui · diff & themes",
                })
            );
        } else {
            println!("{}", GridLayout::for_grid(grid).plain_text(grid));
        }
    } else {
        let _ = TuiRunner::new(TerminalOptions::default()).run(app);
    }
}

#[component]
fn DiffTableApp() -> Element {
    let mut selected = use_signal(|| 0usize);
    let mut theme_idx = use_signal(|| 0usize);
    let themes = ThemePreset::ALL;
    let preset = themes[theme_idx() % themes.len()];
    let rows = [
        (
            "M",
            "src/router.rs",
            "+14 -4",
            "@@ -10,6 +10,16 @@\n- policy.base_backoff_ms * attempt\n+ let scaled = policy.base_backoff_ms << shift;\n+ scaled.min(policy.max_backoff_ms)",
        ),
        (
            "M",
            "src/cache.rs",
            "+11 -2",
            "@@ -18,4 +18,13 @@\n+ if self.entries.len() >= self.capacity {\n+     self.evict_oldest();\n+ }",
        ),
        (
            "A",
            "tests/retry.rs",
            "+24 -0",
            "@@ -0,0 +1,24 @@\n+ #[test]\n+ fn caps_exponential_backoff_at_2400ms() {}",
        ),
    ];
    let (_, active_file, _, active_diff) = rows[selected()];

    rsx! {
        View {
            direction: FlexDirection::Column,
            width: Val::Percent(100.0),
            height: Val::Percent(100.0),
            bg: Color::Rgb(30, 30, 46),
            fg: Color::Rgb(205, 214, 244),
            on_key: move |key: TuiKeyEvent| {
                match key.code {
                    TuiKeyCode::Char('j') | TuiKeyCode::Down => selected.set((selected() + 1) % rows.len()),
                    TuiKeyCode::Char('k') | TuiKeyCode::Up => selected.set(selected().saturating_sub(1)),
                    TuiKeyCode::Char('t') => theme_idx.set((theme_idx() + 1) % themes.len()),
                    _ => {}
                }
            },
            View {
                direction: FlexDirection::Row,
                width: Val::Percent(100.0),
                height: Val::Px(1.0),
                column_gap: 1,
                bg: Color::Rgb(24, 24, 37),
                Badge { label: "vmux tui git".to_string(), fg: Color::Rgb(17, 17, 27), bg: Color::Rgb(166, 227, 161), bold: true }
                Text { text: active_file.to_string(), fg: Color::Rgb(205, 214, 244), bold: true, flex_grow: 1.0 }
                Badge { label: format!("theme: {}", preset.id()), fg: Color::Rgb(205, 214, 244), bg: Color::Rgb(49, 50, 68), bold: false }
            }
            View {
                direction: FlexDirection::Row,
                width: Val::Percent(100.0),
                flex_grow: 1.0,
                View {
                    direction: FlexDirection::Column,
                    width: Val::Px(34.0),
                    height: Val::Percent(100.0),
                    bg: Color::Rgb(24, 24, 37),
                    padding: EdgeInsets::all(1),
                    Text { text: "CHANGED FILES".to_string(), fg: Color::Rgb(137, 180, 250), bold: true }
                    for (idx, (status, path, stat, _)) in rows.iter().enumerate() {
                        View {
                            key: "{idx}",
                            direction: FlexDirection::Row,
                            width: Val::Percent(100.0),
                            height: Val::Px(1.0),
                            column_gap: 1,
                            bg: if idx == selected() { Color::Rgb(49, 50, 68) } else { Color::Rgb(24, 24, 37) },
                            Text { text: (*status).to_string(), fg: Color::Rgb(249, 226, 175), bold: true }
                            Text { text: (*path).to_string(), fg: Color::Rgb(205, 214, 244), flex_grow: 1.0 }
                            Text { text: (*stat).to_string(), fg: Color::Rgb(166, 227, 161) }
                        }
                    }
                }
                View {
                    direction: FlexDirection::Column,
                    flex_grow: 1.0,
                    height: Val::Percent(100.0),
                    padding: EdgeInsets::all(1),
                    for (idx, line) in active_diff.lines().enumerate() {
                        Text {
                            key: "{idx}",
                            text: line.to_string(),
                            fg: if line.starts_with('+') {
                                Color::Rgb(166, 227, 161)
                            } else if line.starts_with('-') {
                                Color::Rgb(243, 139, 168)
                            } else if line.starts_with("@@") {
                                Color::Rgb(137, 180, 250)
                            } else {
                                Color::Rgb(205, 214, 244)
                            },
                        }
                    }
                }
            }
            View {
                direction: FlexDirection::Row,
                width: Val::Percent(100.0),
                height: Val::Px(1.0),
                column_gap: 2,
                bg: Color::Rgb(24, 24, 37),
                KeyHint { shortcut: "j/k".to_string(), label: "file".to_string(), key_fg: Color::Rgb(137, 180, 250), label_fg: Color::Rgb(147, 153, 178) }
                KeyHint { shortcut: "t".to_string(), label: "cycle 15 themes".to_string(), key_fg: Color::Rgb(166, 227, 161), label_fg: Color::Rgb(147, 153, 178) }
            }
        }
    }
}
