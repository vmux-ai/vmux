use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_ecs::Order;

use super::{
    CleanPrompt, Cockpit, CockpitAction, CockpitDecided, CockpitFocus, CockpitFrame, CockpitInput,
    CockpitLayout, CockpitPanel, CockpitProfile, CockpitSelection, CockpitSet, CockpitStatus,
    CockpitStorage, CockpitViewport, CockpitWorktree, PromptDecided, PromptSelection,
    RenderedFrame, TerminalKey, TerminalMode,
};

pub(super) struct CockpitInputPlugin;

impl Plugin for CockpitInputPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (advance_cockpit, advance_prompt).in_set(CockpitSet::Input),
        );
    }
}

type ActiveCockpits<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static ChildOf,
        &'static mut CockpitFocus,
        &'static mut CockpitSelection,
        &'static mut CockpitProfile,
        &'static mut CockpitLayout,
    ),
    With<Cockpit>,
>;

pub(super) type RenderableCockpits<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static CockpitFocus,
        &'static CockpitSelection,
        &'static CockpitProfile,
        &'static CockpitLayout,
        &'static CockpitFrame,
        &'static CockpitStatus,
        &'static CockpitStorage,
        &'static CockpitViewport,
        &'static mut RenderedFrame,
    ),
    With<Cockpit>,
>;

#[derive(SystemParam)]
pub(super) struct CockpitWorktrees<'w, 's> {
    query: Query<
        'w,
        's,
        (
            &'static ChildOf,
            &'static Order,
            &'static Name,
            &'static CockpitWorktree,
        ),
    >,
}

impl CockpitWorktrees<'_, '_> {
    pub(super) fn ordered(&self, cockpit: Entity) -> Vec<(&str, &CockpitWorktree)> {
        let mut rows: Vec<(u32, &str, &CockpitWorktree)> = self
            .query
            .iter()
            .filter(|(parent, _, _, _)| parent.parent() == cockpit)
            .map(|(_, order, name, wt)| (order.0, name.as_str(), wt))
            .collect();
        rows.sort_by_key(|(order, _, _)| *order);
        rows.into_iter().map(|(_, name, wt)| (name, wt)).collect()
    }
}

fn advance_cockpit(
    mut keys: MessageReader<TerminalKey>,
    mut cockpits: ActiveCockpits,
    worktrees: CockpitWorktrees,
    mut mode: ResMut<TerminalMode>,
    mut decided: MessageWriter<CockpitDecided>,
) {
    let inputs: Vec<CockpitInput> = keys.read().map(|event| event.0).collect();
    if inputs.is_empty() {
        return;
    }
    for (entity, parent, mut focus, mut selection, mut profile, mut layout) in &mut cockpits {
        let items = worktrees.ordered(entity);
        for &input in &inputs {
            if layout.leader_active {
                layout.leader_active = false;
                if let Some(decision) = (CockpitLeaderDispatch {
                    root: parent.parent(),
                    items: &items,
                })
                .apply(input, &mut focus, &mut profile, &mut layout, &mut mode)
                {
                    decided.write(decision);
                    break;
                }
                continue;
            }
            if let Some(decision) = (CockpitDirectDispatch {
                root: parent.parent(),
                items: &items,
            })
            .apply(
                input,
                &mut focus,
                &mut selection,
                &mut profile,
                &mut layout,
                &mut mode,
            ) {
                decided.write(decision);
                break;
            }
        }
    }
}

struct CockpitLeaderDispatch<'a> {
    root: Entity,
    items: &'a [(&'a str, &'a CockpitWorktree)],
}

impl CockpitLeaderDispatch<'_> {
    fn apply(
        &self,
        input: CockpitInput,
        focus: &mut CockpitFocus,
        profile: &mut CockpitProfile,
        layout: &mut CockpitLayout,
        mode: &mut TerminalMode,
    ) -> Option<CockpitDecided> {
        match input {
            CockpitInput::Left => {
                *focus = super::CycledPane::from((*layout, *focus, !self.items.is_empty(), -1)).0;
            }
            CockpitInput::Right | CockpitInput::NextPane | CockpitInput::Tab => {
                *focus = super::CycledPane::from((*layout, *focus, !self.items.is_empty(), 1)).0;
            }
            CockpitInput::ZoomPane => layout.zoomed = !layout.zoomed,
            CockpitInput::ToggleSidebar => {
                let toggled = super::ToggledSidebar::from((*layout, *focus));
                *layout = toggled.layout;
                *focus = toggled.focus;
            }
            CockpitInput::ConfirmNo => *profile = super::CockpitProfileOps(*profile).next(),
            CockpitInput::Profile => *profile = super::CockpitProfileOps(*profile).prev(),
            CockpitInput::FocusSpaces if !self.items.is_empty() => {
                layout.sidebar_open = true;
                focus.0 = CockpitPanel::Spaces;
            }
            CockpitInput::FocusActions => focus.0 = CockpitPanel::Actions,
            CockpitInput::FocusThemes => focus.0 = CockpitPanel::Themes,
            CockpitInput::ThemeNext => mode.theme = mode.theme.next(),
            CockpitInput::ThemePrev => mode.theme = mode.theme.prev(),
            CockpitInput::Quit | CockpitInput::Interrupt => {
                return Some(CockpitDecided {
                    root: self.root,
                    action: CockpitAction::Quit,
                    branch: None,
                    path: None,
                    profile: *profile,
                    theme: mode.theme,
                });
            }
            _ => {}
        }
        None
    }
}

struct CockpitDirectDispatch<'a> {
    root: Entity,
    items: &'a [(&'a str, &'a CockpitWorktree)],
}

impl CockpitDirectDispatch<'_> {
    fn apply(
        &self,
        input: CockpitInput,
        focus: &mut CockpitFocus,
        selection: &mut CockpitSelection,
        profile: &mut CockpitProfile,
        layout: &mut CockpitLayout,
        mode: &mut TerminalMode,
    ) -> Option<CockpitDecided> {
        match input {
            CockpitInput::Leader => layout.leader_active = true,
            CockpitInput::Up => self.move_selection(focus.0, selection, mode, -1),
            CockpitInput::Down => self.move_selection(focus.0, selection, mode, 1),
            CockpitInput::Left => *profile = super::CockpitProfileOps(*profile).prev(),
            CockpitInput::Right | CockpitInput::Profile => {
                *profile = super::CockpitProfileOps(*profile).next();
            }
            CockpitInput::ThemeNext => mode.theme = mode.theme.next(),
            CockpitInput::ThemePrev => mode.theme = mode.theme.prev(),
            CockpitInput::ZoomPane => layout.zoomed = !layout.zoomed,
            CockpitInput::ToggleSidebar => {
                let toggled = super::ToggledSidebar::from((*layout, *focus));
                *layout = toggled.layout;
                *focus = toggled.focus;
            }
            CockpitInput::FocusSpaces if !self.items.is_empty() => {
                layout.sidebar_open = true;
                focus.0 = CockpitPanel::Spaces;
            }
            CockpitInput::FocusActions => focus.0 = CockpitPanel::Actions,
            CockpitInput::FocusThemes => focus.0 = CockpitPanel::Themes,
            CockpitInput::Tab | CockpitInput::NextPane => {
                *focus = super::CycledPane::from((*layout, *focus, !self.items.is_empty(), 1)).0;
            }
            CockpitInput::Enter => {
                if focus.0 == CockpitPanel::Themes {
                    focus.0 = CockpitPanel::Actions;
                    return None;
                }
                let selected = self.items.get(selection.worktree_index).map(|(_, wt)| *wt);
                return Some(CockpitDecided {
                    root: self.root,
                    action: super::CockpitSelectionOps(*selection).action(),
                    branch: selected.and_then(|wt| wt.branch.clone()),
                    path: selected.map(|wt| wt.path.clone()),
                    profile: *profile,
                    theme: mode.theme,
                });
            }
            CockpitInput::Quit | CockpitInput::Interrupt | CockpitInput::Escape => {
                return Some(CockpitDecided {
                    root: self.root,
                    action: CockpitAction::Quit,
                    branch: None,
                    path: None,
                    profile: *profile,
                    theme: mode.theme,
                });
            }
            CockpitInput::FocusSpaces
            | CockpitInput::ConfirmYes
            | CockpitInput::ConfirmNo
            | CockpitInput::ToggleExpand
            | CockpitInput::ToggleFollow => {}
        }
        None
    }

    fn move_selection(
        &self,
        panel: CockpitPanel,
        selection: &mut CockpitSelection,
        mode: &mut TerminalMode,
        delta: isize,
    ) {
        match panel {
            CockpitPanel::Actions => {
                let count = CockpitAction::ALL.len() as isize;
                selection.action_index =
                    (selection.action_index as isize + delta).rem_euclid(count) as usize;
            }
            CockpitPanel::Spaces if !self.items.is_empty() => {
                let count = self.items.len() as isize;
                selection.worktree_index =
                    (selection.worktree_index as isize + delta).rem_euclid(count) as usize;
            }
            CockpitPanel::Spaces => {}
            CockpitPanel::Themes => {
                mode.theme = if delta < 0 {
                    mode.theme.prev()
                } else {
                    mode.theme.next()
                };
            }
        }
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
