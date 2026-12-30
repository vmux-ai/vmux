#![allow(non_snake_case)]

use bevy_app::App;
use bevy_ecs::prelude::With;
use dioxus::prelude::*;
use vmux_ecs::{PagePresented, UiSurface};
use vmux_sdk::tui::prelude::*;
use vmux_sdk::tui::{CellGrid, CellGridSvg, TerminalOptions, TuiSession};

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
        UiSurface::new("vmux://example/approval", "Approval Modal", &[]),
        PagePresented,
        (
            TuiPage::default(),
            TuiPageMount(ApprovalModalApp as fn() -> _),
        ),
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
                    title: "vmux tui · approval modal",
                })
            );
        } else {
            println!("{}", String::from(grid));
        }
    } else {
        let _ = TuiRunOutcome::try_from((TuiRunner::default(), app));
    }
}

#[component]
fn ApprovalModalApp() -> Element {
    let mut decision = use_signal(|| "Awaiting explicit approval".to_string());
    let mut show_palette = use_signal(|| false);

    rsx! {
        View {
            direction: Direction::Column,
            width: Val::Percent(100.0),
            height: Val::Percent(100.0),
            bg: Color::Rgb(30, 30, 46),
            fg: Color::Rgb(205, 214, 244),
            on_key: move |key: TuiKeyEvent| {
                match key.code {
                    TuiKeyCode::Char('y') => decision.set("Approved once · running cargo test".to_string()),
                    TuiKeyCode::Char('a') => decision.set("Allowed for session · running cargo test".to_string()),
                    TuiKeyCode::Char('n') => decision.set("Denied tool call".to_string()),
                    TuiKeyCode::Char('k') if key.modifiers.ctrl => show_palette.set(!show_palette()),
                    _ => {}
                }
            },
            View {
                direction: Direction::Row,
                width: Val::Percent(100.0),
                height: Val::Px(1.0),
                column_gap: 1,
                bg: Color::Rgb(24, 24, 37),
                Badge { label: "vmux tui start".to_string(), fg: Color::Rgb(17, 17, 27), bg: Color::Rgb(137, 180, 250), bold: true }
                Badge { label: "Claude Code".to_string(), fg: Color::Rgb(205, 214, 244), bg: Color::Rgb(49, 50, 68), bold: true }
                Text { text: decision(), fg: Color::Rgb(249, 226, 175), flex_grow: 1.0 }
            }
            View {
                direction: Direction::Column,
                flex_grow: 1.0,
                padding: EdgeInsets::from(2),
                Text { text: "User: Run pulse-api integration tests before opening the PR.".to_string(), fg: Color::Rgb(205, 214, 244) }
                Text { text: "Agent: Requesting approval to run shell command in worktree.".to_string(), fg: Color::Rgb(147, 153, 178) }
                Modal {
                    width: Val::Px(64.0),
                    border_color: Color::Rgb(249, 226, 175),
                    bg: Color::Rgb(24, 24, 37),
                    Text { text: "Approve Tool Call · terminal_run".to_string(), fg: Color::Rgb(249, 226, 175), bold: true }
                    Text { text: "Command: cargo test -p pulse-api --locked".to_string(), fg: Color::Rgb(166, 227, 161), bold: true }
                    Text { text: "Sandbox: Seatbelt (write: worktree + TMPDIR, no network)".to_string(), fg: Color::Rgb(147, 153, 178) }
                    View {
                        direction: Direction::Row,
                        column_gap: 2,
                        KeyHint { shortcut: "y".to_string(), label: "Allow once".to_string(), key_fg: Color::Rgb(166, 227, 161), label_fg: Color::Rgb(205, 214, 244) }
                        KeyHint { shortcut: "a".to_string(), label: "Always allow".to_string(), key_fg: Color::Rgb(137, 180, 250), label_fg: Color::Rgb(205, 214, 244) }
                        KeyHint { shortcut: "n".to_string(), label: "Deny".to_string(), key_fg: Color::Rgb(243, 139, 168), label_fg: Color::Rgb(205, 214, 244) }
                    }
                }
                if show_palette() {
                    Popover {
                        left: Val::Px(12.0),
                        top: Val::Px(5.0),
                        width: Val::Px(46.0),
                        border_color: Color::Rgb(137, 180, 250),
                        bg: Color::Rgb(24, 24, 37),
                        Text { text: "Command Palette: /make-pr · /review-file · /note".to_string(), fg: Color::Rgb(205, 214, 244) }
                    }
                }
            }
            View {
                direction: Direction::Row,
                width: Val::Percent(100.0),
                height: Val::Px(1.0),
                column_gap: 2,
                bg: Color::Rgb(24, 24, 37),
                KeyHint { shortcut: "y/a/n".to_string(), label: "decide".to_string(), key_fg: Color::Rgb(249, 226, 175), label_fg: Color::Rgb(147, 153, 178) }
                KeyHint { shortcut: "Ctrl+K".to_string(), label: "palette".to_string(), key_fg: Color::Rgb(137, 180, 250), label_fg: Color::Rgb(147, 153, 178) }
            }
        }
    }
}
