use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_contract::bookmark::{BookmarkToggleActiveRequest, PinUrlRequest, ToggleForUrlRequest};
use vmux_ecs::PageMetadata;
#[cfg(test)]
use vmux_feature::manifest::FeaturePlugin;

use crate::stack::{ActiveTabParam, LayoutFocus, Stack};

use super::command::LayoutRequestSet;

#[vmux_feature::command::command("bookmark_toggle_active")]
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
struct BookmarkToggleActiveCommand;

#[vmux_feature::command::command("bookmark_pin_active")]
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
struct BookmarkPinActiveCommand;

pub(super) struct BookmarkBridgePlugin;

impl Plugin for BookmarkBridgePlugin {
    fn build(&self, app: &mut App) {
        #[cfg(test)]
        app.add_plugins(FeaturePlugin::new(crate::Feature::MANIFEST));
        app.add_plugins(vmux_feature::command::CommandMessagePlugin {
            registrations: &[
                BookmarkToggleActiveCommand::COMMAND_MESSAGE,
                BookmarkPinActiveCommand::COMMAND_MESSAGE,
            ],
        })
        .add_message::<BookmarkToggleActiveCommand>()
        .add_message::<BookmarkPinActiveCommand>()
        .add_message::<BookmarkToggleActiveRequest>()
        .add_message::<ToggleForUrlRequest>()
        .add_message::<PinUrlRequest>()
        .add_systems(
            Update,
            (toggle_active, pin_active).in_set(LayoutRequestSet::Handle),
        );
    }
}

fn toggle_active(
    mut toggle_commands: MessageReader<BookmarkToggleActiveCommand>,
    mut toggle_requests: MessageReader<BookmarkToggleActiveRequest>,
    active_tab_param: ActiveTabParam,
    focus: LayoutFocus,
    stack_meta: Query<&PageMetadata, With<Stack>>,
    mut toggle_url: MessageWriter<ToggleForUrlRequest>,
) {
    let toggle_count = toggle_commands.read().count() + toggle_requests.read().count();
    if toggle_count == 0 {
        return;
    }
    let (_, _, Some(stack)) = focus.resolve(active_tab_param.get()) else {
        return;
    };
    let Ok(meta) = stack_meta.get(stack) else {
        return;
    };
    if meta.url.is_empty() {
        return;
    }
    for _ in 0..toggle_count {
        toggle_url.write(ToggleForUrlRequest {
            metadata: meta.clone(),
        });
    }
}

fn pin_active(
    mut pin_commands: PopulatedMessageReader<BookmarkPinActiveCommand>,
    active_tab_param: ActiveTabParam,
    focus: LayoutFocus,
    stack_meta: Query<&PageMetadata, With<Stack>>,
    mut pin_url: MessageWriter<PinUrlRequest>,
) {
    let pin_count = pin_commands.read().count();
    let (_, _, Some(stack)) = focus.resolve(active_tab_param.get()) else {
        return;
    };
    let Ok(meta) = stack_meta.get(stack) else {
        return;
    };
    if meta.url.is_empty() {
        return;
    }
    for _ in 0..pin_count {
        pin_url.write(PinUrlRequest {
            metadata: meta.clone(),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_id_dispatches_the_typed_bookmark_request() {
        let mut app = App::new();
        app.add_plugins((
            (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
            FeaturePlugin::new(crate::Feature::MANIFEST),
            vmux_feature::command::CommandRuntimePlugin,
            vmux_feature::command::CommandMessagePlugin {
                registrations: &[BookmarkToggleActiveCommand::COMMAND_MESSAGE],
            },
        ))
        .add_message::<BookmarkToggleActiveCommand>();
        let caller = app.world_mut().spawn_empty().id();
        app.world_mut()
            .resource_mut::<Messages<vmux_feature::command::CommandInvocation>>()
            .write(vmux_feature::command::CommandInvocation::new(
                caller,
                "bookmark_toggle_active",
            ));

        app.update();

        let request_count = app
            .world_mut()
            .resource_mut::<Messages<BookmarkToggleActiveCommand>>()
            .drain()
            .count();
        assert_eq!(request_count, 1);
    }
}
