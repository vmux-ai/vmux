#![allow(non_snake_case)]

use bevy_app::{App, AppExit};
use bevy_ecs::prelude::With;
use dioxus::prelude::*;
use vmux_ecs::{PagePresented, UiSurface};
use vmux_sdk::tui::prelude::*;
use vmux_sdk::tui::{CellGrid, CellGridSvg, GridLayout, TerminalOptions, TuiSession};

fn main() {
    let headless = std::env::var_os("VMUX_EXAMPLE_HEADLESS").is_some();
    let emit_svg = std::env::var_os("VMUX_EXAMPLE_SVG").is_some();
    let mut app = App::new();
    if headless {
        app.add_plugins(TuiPlugin::headless(150, 28));
    } else {
        app.add_plugins(TuiPlugin::interactive(TerminalOptions::default()));
    }
    app.world_mut().spawn((
        UiSurface::new("vmux://example/workspace", "Workspace", &[]),
        PagePresented,
        TuiPage::new(WorkspaceApp),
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
                    title: "vmux tui · workspace",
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
fn WorkspaceApp() -> Element {
    let mut active_pane = use_signal(|| 0usize);
    let mut active_space = use_signal(|| 0usize);
    let spaces = ["Pulse API", "Docs", "Personal"];
    let panes = [
        (
            "Code · src/router.rs",
            vec![
                "1  pub fn backoff_delay_ms(attempt: u8) -> u64 {",
                "2      let shift = u32::from(attempt.saturating_sub(1).min(6));",
                "3      (150u64 << shift).min(2_400)",
                "4  }",
            ],
        ),
        (
            "Terminal · cargo test",
            vec![
                "$ cargo test -p pulse-api",
                "running 12 tests",
                "test router::retry_backoff_caps_at_2400ms ... ok",
                "test result: ok. 12 passed; 0 failed",
            ],
        ),
    ];

    rsx! {
        View {
            direction: FlexDirection::Column,
            width: Val::Percent(100.0),
            height: Val::Percent(100.0),
            bg: Color::Rgb(30, 30, 46),
            fg: Color::Rgb(205, 214, 244),
            on_key: move |key: TuiKeyEvent| {
                match key.code {
                    TuiKeyCode::Tab | TuiKeyCode::Char('l') => active_pane.set((active_pane() + 1) % 2),
                    TuiKeyCode::Char('h') => active_pane.set((active_pane() + 1) % 2),
                    TuiKeyCode::Char('j') => active_space.set((active_space() + 1) % spaces.len()),
                    TuiKeyCode::Char('k') => active_space.set(active_space().saturating_sub(1)),
                    _ => {}
                }
            },
            View {
                direction: FlexDirection::Row,
                width: Val::Percent(100.0),
                height: Val::Px(1.0),
                column_gap: 1,
                bg: Color::Rgb(24, 24, 37),
                Badge { label: "vmux tui".to_string(), fg: Color::Rgb(17, 17, 27), bg: Color::Rgb(137, 180, 250), bold: true }
                Text { text: format!("Space: {}", spaces[active_space()]), fg: Color::Rgb(166, 227, 161), bold: true, flex_grow: 1.0 }
                Text { text: "2 panes".to_string(), fg: Color::Rgb(147, 153, 178) }
            }
            View {
                direction: FlexDirection::Row,
                width: Val::Percent(100.0),
                flex_grow: 1.0,
                View {
                    direction: FlexDirection::Column,
                    width: Val::Px(22.0),
                    height: Val::Percent(100.0),
                    bg: Color::Rgb(24, 24, 37),
                    padding: EdgeInsets::all(1),
                    Text { text: "SPACES".to_string(), fg: Color::Rgb(137, 180, 250), bold: true }
                    for (idx, name) in spaces.iter().enumerate() {
                        Text {
                            key: "{idx}",
                            text: format!("{} {}", if idx == active_space() { ">" } else { " " }, name),
                            fg: if idx == active_space() { Color::Rgb(205, 214, 244) } else { Color::Rgb(147, 153, 178) },
                            bold: idx == active_space(),
                        }
                    }
                }
                for (idx, (title, lines)) in panes.iter().enumerate() {
                    View {
                        key: "{idx}",
                        direction: FlexDirection::Column,
                        width: Val::Px(64.0),
                        flex_grow: 1.0,
                        height: Val::Percent(100.0),
                        border: BorderStyle::Rounded,
                        border_color: if idx == active_pane() { Color::Rgb(137, 180, 250) } else { Color::Rgb(69, 71, 90) },
                        padding: EdgeInsets::all(1),
                        Text { text: (*title).to_string(), fg: Color::Rgb(137, 180, 250), bold: true }
                        for (line_idx, line) in lines.iter().enumerate() {
                            Text { key: "{line_idx}", text: (*line).to_string(), fg: Color::Rgb(205, 214, 244) }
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
                KeyHint { shortcut: "Tab".to_string(), label: "focus pane".to_string(), key_fg: Color::Rgb(137, 180, 250), label_fg: Color::Rgb(147, 153, 178) }
                KeyHint { shortcut: "j/k".to_string(), label: "switch space".to_string(), key_fg: Color::Rgb(166, 227, 161), label_fg: Color::Rgb(147, 153, 178) }
                KeyHint { shortcut: "Ctrl+C".to_string(), label: "quit".to_string(), key_fg: Color::Rgb(147, 153, 178), label_fg: Color::Rgb(147, 153, 178) }
            }
        }
    }
}

#[allow(dead_code)]
fn _exit_type() -> AppExit {
    AppExit::Success
}
