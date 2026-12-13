use bevy_cef::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::{message::MessageReader, system::SystemParam};
use bevy_window::Window;
use vmux_api::command_bar::{CommandBarPickRow, CommandBarPicker};
use vmux_ecs::PageMetadata;
use vmux_ecs::launcher::RendersLauncherPanel;
use vmux_ecs::page::HostsPage;
use vmux_ui::i18n::Locale;

use crate::host::command_bar::panel::CommandBarPanelActive;
use crate::host::snapshot::{
    CommandBarContextSnapshot, CommandBarPagesSnapshot, CommandBarProjectRoots,
    CommandBarWorkSnapshot, CommandBarWorkspaceSnapshot,
};
use crate::{CommandBarProjector, CommandInvocation, ResolvedLocale};

#[crate::command(message)]
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct CommandBarToggleRequest;

impl TryFrom<&CommandInvocation> for CommandBarToggleRequest {
    type Error = ();

    fn try_from(invocation: &CommandInvocation) -> Result<Self, Self::Error> {
        (invocation.id == "command_bar_open")
            .then_some(Self)
            .ok_or(())
    }
}

#[crate::command(message)]
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct CommandBarEditPageRequest;

impl TryFrom<&CommandInvocation> for CommandBarEditPageRequest {
    type Error = ();

    fn try_from(invocation: &CommandInvocation) -> Result<Self, Self::Error> {
        (invocation.id == "command_bar_edit_page")
            .then_some(Self)
            .ok_or(())
    }
}

#[crate::command(message)]
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct CommandBarPathRequest;

impl TryFrom<&CommandInvocation> for CommandBarPathRequest {
    type Error = ();

    fn try_from(invocation: &CommandInvocation) -> Result<Self, Self::Error> {
        (invocation.id == "command_bar_open_path")
            .then_some(Self)
            .ok_or(())
    }
}

#[crate::command(message)]
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct CommandBarCommandsRequest;

impl TryFrom<&CommandInvocation> for CommandBarCommandsRequest {
    type Error = ();

    fn try_from(invocation: &CommandInvocation) -> Result<Self, Self::Error> {
        (invocation.id == "command_bar_open_commands")
            .then_some(Self)
            .ok_or(())
    }
}

#[derive(Message, Clone, Debug, Default, PartialEq, Eq)]
pub struct CommandBarOpenRequest {
    pub(super) query: Option<String>,
    pub(super) picker: Option<CommandBarPicker>,
    pub(super) picks: Vec<CommandBarPickRow>,
    pub(super) picker_label: String,
    pub(super) picker_placeholder: String,
    pub(super) picker_typed: bool,
    pub(super) picker_numbered: bool,
    pub(super) replace_active_stack: bool,
    pub(super) keep_open: bool,
}

impl CommandBarOpenRequest {
    pub fn query(query: impl Into<String>) -> Self {
        Self {
            query: Some(query.into()),
            keep_open: true,
            ..Default::default()
        }
    }

    pub fn picker_with(
        picker: CommandBarPicker,
        picks: Vec<CommandBarPickRow>,
        label: impl Into<String>,
        placeholder: impl Into<String>,
        typed: bool,
        numbered: bool,
    ) -> Self {
        Self {
            query: Some(String::new()),
            picker: Some(picker),
            picks,
            picker_label: label.into(),
            picker_placeholder: placeholder.into(),
            picker_typed: typed,
            picker_numbered: numbered,
            keep_open: true,
            ..Default::default()
        }
    }
}

type LauncherLayouts<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        Has<CommandBarPanelActive>,
        Option<&'static HostWindow>,
    ),
    With<RendersLauncherPanel>,
>;

type BrowserPageFilter = Or<(With<WebviewSource>, With<HostsPage>)>;

#[derive(SystemParam)]
pub(super) struct OpenRequests<'w, 's> {
    invocations: MessageReader<'w, 's, CommandInvocation>,
    toggle: MessageReader<'w, 's, CommandBarToggleRequest>,
    edit_page: MessageReader<'w, 's, CommandBarEditPageRequest>,
    path: MessageReader<'w, 's, CommandBarPathRequest>,
    commands: MessageReader<'w, 's, CommandBarCommandsRequest>,
    open: MessageReader<'w, 's, CommandBarOpenRequest>,
}

impl OpenRequests<'_, '_> {
    pub(super) fn read(&mut self) -> (bool, bool, bool, CommandBarOpenRequest) {
        let mut should_toggle = false;
        let mut should_dismiss = false;
        let mut should_dismiss_nav = false;
        let mut request = CommandBarOpenRequest::default();
        if self.toggle.read().count() > 0 {
            should_toggle = true;
            request.query = Some(String::new());
        }
        if self.edit_page.read().count() > 0 {
            should_toggle = true;
            request.replace_active_stack = true;
        }
        if self.path.read().count() > 0 {
            should_toggle = true;
            request.query = Some("/".to_string());
        }
        if self.commands.read().count() > 0 {
            should_toggle = true;
            request.query = Some(">".to_string());
        }
        for open in self.open.read() {
            should_toggle = true;
            request.replace_active_stack |= open.replace_active_stack;
            request.keep_open |= open.keep_open || open.query.is_some() || open.picker.is_some();
            if open.query.is_some() {
                request.query.clone_from(&open.query);
            }
            if open.picker.is_some() {
                request.picker.clone_from(&open.picker);
                request.picks.clone_from(&open.picks);
                request.picker_label.clone_from(&open.picker_label);
                request
                    .picker_placeholder
                    .clone_from(&open.picker_placeholder);
                request.picker_typed = open.picker_typed;
                request.picker_numbered = open.picker_numbered;
            }
        }
        for invocation in self.invocations.read() {
            match invocation.id.as_str() {
                "stack_close" => {
                    should_dismiss = true;
                }
                "stack_next" | "stack_previous" | "select_pane_left" | "select_pane_right"
                | "select_pane_up" | "select_pane_down" => {
                    should_dismiss_nav = true;
                }
                _ => {
                    continue;
                }
            }
        }
        (should_toggle, should_dismiss, should_dismiss_nav, request)
    }
}

#[derive(SystemParam)]
pub(super) struct OpenSources<'w, 's> {
    layouts: LauncherLayouts<'w, 's>,
    windows: Query<'w, 's, &'static Window>,
    children: Query<'w, 's, &'static Children>,
    metadata: Query<'w, 's, &'static PageMetadata, BrowserPageFilter>,
    pub(super) workspace: Single<'w, 's, &'static CommandBarWorkspaceSnapshot>,
    pub(super) projects: Single<'w, 's, &'static CommandBarProjectRoots>,
    pub(super) context: Single<'w, 's, &'static CommandBarContextSnapshot>,
    pub(super) pages: Single<'w, 's, &'static CommandBarPagesSnapshot>,
    pub(super) work: Single<'w, 's, &'static CommandBarWorkSnapshot>,
    pub(super) projector: CommandBarProjector<'w, 's>,
    locale: Option<Res<'w, ResolvedLocale>>,
}

impl OpenSources<'_, '_> {
    pub(super) fn layout(&self) -> Option<(Entity, bool)> {
        self.layouts
            .iter()
            .find(|(_, _, host)| {
                host.is_some_and(|host| self.windows.get(host.0).is_ok_and(|window| window.focused))
            })
            .or_else(|| self.layouts.iter().next())
            .map(|(entity, open, _)| (entity, open))
    }

    pub(super) fn current_url(&self, override_url: Option<String>) -> String {
        if let Some(url) = override_url {
            return url;
        }
        self.workspace
            .stack
            .and_then(|stack| {
                let Ok(children) = self.children.get(stack) else {
                    return None;
                };
                children
                    .iter()
                    .find_map(|entity| self.metadata.get(entity).ok())
            })
            .map(|metadata| metadata.url.clone())
            .unwrap_or_default()
    }

    pub(super) fn locale(&self) -> Locale {
        self.locale
            .as_deref()
            .map(|locale| locale.0.clone())
            .unwrap_or_else(Locale::preferred)
    }
}
