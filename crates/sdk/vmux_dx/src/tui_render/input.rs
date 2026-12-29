use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::Order;

use super::{
    CleanPrompt, Cockpit, CockpitAction, CockpitDecided, CockpitFocus, CockpitInput, CockpitLayout,
    CockpitPanel, CockpitProfile, CockpitSelection, CockpitSet, CockpitWorktree, CycledPane,
    PromptDecided, PromptSelection, TerminalKey, TerminalMode, ToggledSidebar,
};
use crate::tui_theme::ThemePreset;

pub(super) struct CockpitInputPlugin;

impl Plugin for CockpitInputPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (advance_cockpit, advance_prompt).in_set(CockpitSet::Input),
        );
    }
}

fn advance_cockpit(
    mut keys: MessageReader<TerminalKey>,
    mut cockpits: Query<
        (
            Entity,
            &ChildOf,
            &mut CockpitFocus,
            &mut CockpitSelection,
            &mut CockpitProfile,
            &mut CockpitLayout,
        ),
        With<Cockpit>,
    >,
    worktrees: Query<(&ChildOf, &Order, &Name, &CockpitWorktree)>,
    mut mode: Single<&mut TerminalMode>,
    mut decided: MessageWriter<CockpitDecided>,
) {
    let inputs: Vec<CockpitInput> = keys.read().map(|event| event.0).collect();
    if inputs.is_empty() {
        return;
    }
    for (entity, parent, mut focus, mut selection, mut profile, mut layout) in &mut cockpits {
        let mut rows: Vec<(u32, &str, &CockpitWorktree)> = worktrees
            .iter()
            .filter(|(parent, _, _, _)| parent.parent() == entity)
            .map(|(_, order, name, wt)| (order.0, name.as_str(), wt))
            .collect();
        rows.sort_by_key(|(order, _, _)| *order);
        let items: Vec<(&str, &CockpitWorktree)> =
            rows.into_iter().map(|(_, name, wt)| (name, wt)).collect();
        for &input in &inputs {
            if layout.leader_active {
                layout.leader_active = false;
                if let Ok(decision) = CockpitDecided::try_from(CockpitLeaderDispatch {
                    root: parent.parent(),
                    items: &items,
                    input,
                    focus: &mut focus,
                    profile: &mut profile,
                    layout: &mut layout,
                    mode: &mut mode,
                }) {
                    decided.write(decision);
                    break;
                }
                continue;
            }
            if let Ok(decision) = CockpitDecided::try_from(CockpitDirectDispatch {
                root: parent.parent(),
                items: &items,
                input,
                focus: &mut focus,
                selection: &mut selection,
                profile: &mut profile,
                layout: &mut layout,
                mode: &mut mode,
            }) {
                decided.write(decision);
                break;
            }
        }
    }
}

struct CockpitLeaderDispatch<'a> {
    root: Entity,
    items: &'a [(&'a str, &'a CockpitWorktree)],
    input: CockpitInput,
    focus: &'a mut CockpitFocus,
    profile: &'a mut CockpitProfile,
    layout: &'a mut CockpitLayout,
    mode: &'a mut TerminalMode,
}

impl TryFrom<CockpitLeaderDispatch<'_>> for CockpitDecided {
    type Error = ();

    fn try_from(dispatch: CockpitLeaderDispatch<'_>) -> Result<Self, Self::Error> {
        match dispatch.input {
            CockpitInput::Left => {
                *dispatch.focus = CycledPane::from((
                    *dispatch.layout,
                    *dispatch.focus,
                    !dispatch.items.is_empty(),
                    -1,
                ))
                .0;
            }
            CockpitInput::Right | CockpitInput::NextPane | CockpitInput::Tab => {
                *dispatch.focus = CycledPane::from((
                    *dispatch.layout,
                    *dispatch.focus,
                    !dispatch.items.is_empty(),
                    1,
                ))
                .0;
            }
            CockpitInput::ZoomPane => dispatch.layout.zoomed = !dispatch.layout.zoomed,
            CockpitInput::ToggleSidebar => {
                let toggled = ToggledSidebar::from((*dispatch.layout, *dispatch.focus));
                *dispatch.layout = toggled.layout;
                *dispatch.focus = toggled.focus;
            }
            CockpitInput::ConfirmNo => {
                *dispatch.profile = CockpitProfile::from((*dispatch.profile, 1));
            }
            CockpitInput::Profile => {
                *dispatch.profile = CockpitProfile::from((*dispatch.profile, -1));
            }
            CockpitInput::FocusSpaces if !dispatch.items.is_empty() => {
                dispatch.layout.sidebar_open = true;
                dispatch.focus.0 = CockpitPanel::Spaces;
            }
            CockpitInput::FocusActions => dispatch.focus.0 = CockpitPanel::Actions,
            CockpitInput::FocusThemes => dispatch.focus.0 = CockpitPanel::Themes,
            CockpitInput::ThemeNext => {
                dispatch.mode.theme = ThemePreset::from((dispatch.mode.theme, 1));
            }
            CockpitInput::ThemePrev => {
                dispatch.mode.theme = ThemePreset::from((dispatch.mode.theme, -1));
            }
            CockpitInput::Quit | CockpitInput::Interrupt => {
                return Ok(Self {
                    root: dispatch.root,
                    action: CockpitAction::Quit,
                    branch: None,
                    path: None,
                    profile: *dispatch.profile,
                    theme: dispatch.mode.theme,
                });
            }
            _ => {}
        }
        Err(())
    }
}

struct CockpitDirectDispatch<'a> {
    root: Entity,
    items: &'a [(&'a str, &'a CockpitWorktree)],
    input: CockpitInput,
    focus: &'a mut CockpitFocus,
    selection: &'a mut CockpitSelection,
    profile: &'a mut CockpitProfile,
    layout: &'a mut CockpitLayout,
    mode: &'a mut TerminalMode,
}

impl TryFrom<CockpitDirectDispatch<'_>> for CockpitDecided {
    type Error = ();

    fn try_from(dispatch: CockpitDirectDispatch<'_>) -> Result<Self, Self::Error> {
        match dispatch.input {
            CockpitInput::Leader => dispatch.layout.leader_active = true,
            CockpitInput::Up | CockpitInput::Down => {
                let delta = if dispatch.input == CockpitInput::Up {
                    -1
                } else {
                    1
                };
                match dispatch.focus.0 {
                    CockpitPanel::Actions => {
                        let count = CockpitAction::ALL.len() as isize;
                        dispatch.selection.action_index =
                            (dispatch.selection.action_index as isize + delta).rem_euclid(count)
                                as usize;
                    }
                    CockpitPanel::Spaces if !dispatch.items.is_empty() => {
                        let count = dispatch.items.len() as isize;
                        dispatch.selection.worktree_index =
                            (dispatch.selection.worktree_index as isize + delta).rem_euclid(count)
                                as usize;
                    }
                    CockpitPanel::Spaces => {}
                    CockpitPanel::Themes => {
                        dispatch.mode.theme = ThemePreset::from((dispatch.mode.theme, delta));
                    }
                }
            }
            CockpitInput::Left => {
                *dispatch.profile = CockpitProfile::from((*dispatch.profile, -1));
            }
            CockpitInput::Right | CockpitInput::Profile => {
                *dispatch.profile = CockpitProfile::from((*dispatch.profile, 1));
            }
            CockpitInput::ThemeNext => {
                dispatch.mode.theme = ThemePreset::from((dispatch.mode.theme, 1));
            }
            CockpitInput::ThemePrev => {
                dispatch.mode.theme = ThemePreset::from((dispatch.mode.theme, -1));
            }
            CockpitInput::ZoomPane => dispatch.layout.zoomed = !dispatch.layout.zoomed,
            CockpitInput::ToggleSidebar => {
                let toggled = ToggledSidebar::from((*dispatch.layout, *dispatch.focus));
                *dispatch.layout = toggled.layout;
                *dispatch.focus = toggled.focus;
            }
            CockpitInput::FocusSpaces if !dispatch.items.is_empty() => {
                dispatch.layout.sidebar_open = true;
                dispatch.focus.0 = CockpitPanel::Spaces;
            }
            CockpitInput::FocusActions => dispatch.focus.0 = CockpitPanel::Actions,
            CockpitInput::FocusThemes => dispatch.focus.0 = CockpitPanel::Themes,
            CockpitInput::Tab | CockpitInput::NextPane => {
                *dispatch.focus = CycledPane::from((
                    *dispatch.layout,
                    *dispatch.focus,
                    !dispatch.items.is_empty(),
                    1,
                ))
                .0;
            }
            CockpitInput::Enter => {
                if dispatch.focus.0 == CockpitPanel::Themes {
                    dispatch.focus.0 = CockpitPanel::Actions;
                    return Err(());
                }
                let selected = dispatch
                    .items
                    .get(dispatch.selection.worktree_index)
                    .map(|(_, wt)| *wt);
                return Ok(Self {
                    root: dispatch.root,
                    action: CockpitAction::from(*dispatch.selection),
                    branch: selected.and_then(|wt| wt.branch.clone()),
                    path: selected.map(|wt| wt.path.clone()),
                    profile: *dispatch.profile,
                    theme: dispatch.mode.theme,
                });
            }
            CockpitInput::Quit | CockpitInput::Interrupt | CockpitInput::Escape => {
                return Ok(Self {
                    root: dispatch.root,
                    action: CockpitAction::Quit,
                    branch: None,
                    path: None,
                    profile: *dispatch.profile,
                    theme: dispatch.mode.theme,
                });
            }
            CockpitInput::FocusSpaces
            | CockpitInput::ConfirmYes
            | CockpitInput::ConfirmNo
            | CockpitInput::ToggleExpand
            | CockpitInput::ToggleFollow => {}
        }
        Err(())
    }
}

fn advance_prompt(
    mut keys: MessageReader<TerminalKey>,
    mut prompts: Query<(&ChildOf, &CleanPrompt, &mut PromptSelection)>,
    mut decided: MessageWriter<PromptDecided>,
) {
    let inputs: Vec<CockpitInput> = keys.read().map(|event| event.0).collect();
    if inputs.is_empty() {
        return;
    }
    for (parent, prompt, mut selection) in &mut prompts {
        for &input in &inputs {
            match input {
                CockpitInput::Left
                | CockpitInput::Right
                | CockpitInput::Up
                | CockpitInput::Down
                | CockpitInput::Tab => {
                    selection.0 = !selection.0;
                }
                CockpitInput::ConfirmYes => {
                    decided.write(PromptDecided {
                        root: parent.parent(),
                        confirmed: true,
                        targets: prompt.targets.clone(),
                    });
                    break;
                }
                CockpitInput::ConfirmNo
                | CockpitInput::Quit
                | CockpitInput::Interrupt
                | CockpitInput::Escape => {
                    decided.write(PromptDecided {
                        root: parent.parent(),
                        confirmed: false,
                        targets: Vec::new(),
                    });
                    break;
                }
                CockpitInput::Enter => {
                    decided.write(PromptDecided {
                        root: parent.parent(),
                        confirmed: selection.0,
                        targets: if selection.0 {
                            prompt.targets.clone()
                        } else {
                            Vec::new()
                        },
                    });
                    break;
                }
                _ => {}
            }
        }
    }
}
