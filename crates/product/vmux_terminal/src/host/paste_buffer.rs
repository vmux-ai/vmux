use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::relationship::Relationship;
use vmux_api::command_bar::CommandBarResultItem;
use vmux_api::protocol::{ClientMessage, ProcessId};
use vmux_contract::layout::stack::FocusedStack;
use vmux_contract::{CommandBarContribution, CommandBarQueryChanged, ContributionActivated};
use vmux_ecs::clipboard::Clipboard;
use vmux_ecs::{CreatedAt, DomainSet, KeyboardOwner, Order};
use vmux_manifest::command::{CommandBarOpenRequest, CommandMessagePlugin};
use vmux_transport::{ServiceMessageSet, ServiceRequest};

use super::input_queue::TerminalProcessIndex;
use super::plugin::BracketedPaste;
use super::service::TerminalClipboardWrite;
use crate::LiveTerminal;
use crate::settings::TerminalSettings;

pub const MAX_PASTE_BUFFERS: usize = 50;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum PasteBufferPhase {
    Push,
    Apply,
    Remove,
    Picker,
}

pub(crate) struct PasteBufferPlugin;

impl Plugin for PasteBufferPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(CommandMessagePlugin {
            registrations: &[
                PasteBufferRequest::COMMAND_MESSAGE,
                ChooseBufferRequest::COMMAND_MESSAGE,
                ListBuffersRequest::COMMAND_MESSAGE,
                DeleteBufferRequest::COMMAND_MESSAGE,
            ],
        })
        .init_resource::<PasteBufferSequence>()
        .add_message::<PushPasteBuffer>()
        .add_message::<PasteBufferRequest>()
        .add_message::<ChooseBufferRequest>()
        .add_message::<ListBuffersRequest>()
        .add_message::<DeleteBufferRequest>()
        .add_message::<PasteBufferEntityRequest>()
        .add_message::<DeletePasteBufferRequest>()
        .add_message::<BufferPickerOpenRequested>()
        .add_message::<TerminalClipboardWrite>()
        .add_systems(Startup, spawn_stack_root)
        .configure_sets(
            Update,
            (
                PasteBufferPhase::Push,
                PasteBufferPhase::Apply,
                PasteBufferPhase::Remove,
                PasteBufferPhase::Picker,
            )
                .chain()
                .in_set(DomainSet::Domain),
        )
        .add_systems(
            Update,
            (
                push.in_set(PasteBufferPhase::Push),
                apply_selected.in_set(PasteBufferPhase::Apply),
                remove.in_set(PasteBufferPhase::Remove),
                open_picker.in_set(PasteBufferPhase::Picker),
                apply_osc52_clipboard.after(ServiceMessageSet),
            ),
        )
        .add_observer(contribute)
        .add_observer(activate);
    }
}

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PasteBufferStack;

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PasteBuffer;

#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub struct PasteBufferContent(pub String);

#[derive(Component, Clone, Copy)]
struct PasteBufferContribution(Entity);

#[derive(Resource, Default)]
struct PasteBufferSequence(u32);

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct PushPasteBuffer {
    pub text: String,
}

#[vmux_manifest::command::command("paste_buffer")]
#[derive(Message, Clone, Copy, Debug, Default)]
pub struct PasteBufferRequest;

#[vmux_manifest::command::command("choose_buffer")]
#[derive(Message, Clone, Copy, Debug, Default)]
pub struct ChooseBufferRequest;

#[vmux_manifest::command::command("list_buffers")]
#[derive(Message, Clone, Copy, Debug, Default)]
pub struct ListBuffersRequest;

#[vmux_manifest::command::command("delete_buffer")]
#[derive(Message, Clone, Copy, Debug, Default)]
pub struct DeleteBufferRequest;

#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct PasteBufferEntityRequest {
    pub entity: Entity,
}

#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct DeletePasteBufferRequest {
    pub entity: Entity,
}

#[derive(Message, Clone, Copy, Debug, Default)]
pub struct BufferPickerOpenRequested;

fn spawn_stack_root(existing: Query<(), With<PasteBufferStack>>, mut commands: Commands) {
    if existing.is_empty() {
        commands.spawn((Name::new("PasteBufferStack"), PasteBufferStack));
    }
}

fn push(
    mut requests: PopulatedMessageReader<PushPasteBuffer>,
    stacks: Query<Entity, With<PasteBufferStack>>,
    mut existing: Query<(Entity, &mut Order), With<PasteBuffer>>,
    mut seq: ResMut<PasteBufferSequence>,
    mut commands: Commands,
) {
    let incoming: Vec<String> = requests
        .read()
        .filter(|request| !request.text.is_empty())
        .map(|request| request.text.clone())
        .collect();
    if incoming.is_empty() {
        return;
    }
    let root = stacks.iter().next().unwrap_or_else(|| {
        commands
            .spawn((Name::new("PasteBufferStack"), PasteBufferStack))
            .id()
    });
    let shift = incoming.len() as u32;
    for (entity, mut order) in &mut existing {
        let next = order.0.saturating_add(shift);
        if next as usize >= MAX_PASTE_BUFFERS {
            commands.entity(entity).despawn();
        } else {
            order.0 = next;
        }
    }
    let total = incoming.len();
    for (index, text) in incoming.into_iter().enumerate() {
        let order_idx = (total - 1 - index) as u32;
        if (order_idx as usize) >= MAX_PASTE_BUFFERS {
            continue;
        }
        let name = format!("buffer{:04}", seq.0);
        seq.0 = seq.0.wrapping_add(1);
        commands.spawn((
            Name::new(name),
            PasteBuffer,
            PasteBufferContent(text),
            Order(order_idx),
            CreatedAt::default(),
            ChildOf(root),
        ));
    }
}

fn apply_selected(
    mut top_requests: MessageReader<PasteBufferRequest>,
    mut entity_requests: MessageReader<PasteBufferEntityRequest>,
    buffers: Query<(Entity, &Order, &PasteBufferContent), With<PasteBuffer>>,
    focus: FocusedStack,
    targeted: Query<(&ProcessId, &ChildOf), (LiveTerminal, With<KeyboardOwner>)>,
    all: Query<(&ProcessId, &ChildOf), LiveTerminal>,
    mut service_requests: MessageWriter<ServiceRequest>,
) {
    let top_count = top_requests.read().count();
    let explicit: Vec<Entity> = entity_requests.read().map(|req| req.entity).collect();
    if top_count == 0 && explicit.is_empty() {
        return;
    }
    let process_id = focus
        .stack
        .and_then(|stack| {
            targeted
                .iter()
                .find(|(_, parent)| parent.get() == stack)
                .or_else(|| all.iter().find(|(_, parent)| parent.get() == stack))
                .map(|(pid, _)| *pid)
        })
        .or_else(|| {
            targeted
                .iter()
                .next()
                .or_else(|| all.iter().next())
                .map(|(pid, _)| *pid)
        });
    let Some(process_id) = process_id else {
        return;
    };
    if top_count > 0
        && let Some((_, _, content)) = buffers.iter().min_by_key(|(_, order, _)| order.0)
    {
        for _ in 0..top_count {
            service_requests.write(ServiceRequest(ClientMessage::ProcessInput {
                process_id,
                data: Vec::from(BracketedPaste(content.0.as_bytes())),
            }));
        }
    }
    for entity in explicit {
        if let Ok((_, _, content)) = buffers.get(entity) {
            service_requests.write(ServiceRequest(ClientMessage::ProcessInput {
                process_id,
                data: Vec::from(BracketedPaste(content.0.as_bytes())),
            }));
        }
    }
}

fn remove(
    mut top_requests: MessageReader<DeleteBufferRequest>,
    mut entity_requests: MessageReader<DeletePasteBufferRequest>,
    buffers: Query<(Entity, &Order), With<PasteBuffer>>,
    mut commands: Commands,
) {
    let top_count = top_requests.read().count();
    if top_count > 0 {
        let mut ordered: Vec<(u32, Entity)> = buffers
            .iter()
            .map(|(entity, order)| (order.0, entity))
            .collect();
        ordered.sort_by_key(|(order, _)| *order);
        for (_, entity) in ordered.into_iter().take(top_count) {
            commands.entity(entity).despawn();
        }
    }
    for req in entity_requests.read() {
        if buffers.contains(req.entity) {
            commands.entity(req.entity).despawn();
        }
    }
}

fn open_picker(
    mut choose_requests: MessageReader<ChooseBufferRequest>,
    mut list_requests: MessageReader<ListBuffersRequest>,
    mut picker_opened: MessageWriter<BufferPickerOpenRequested>,
    mut command_bar_open: Option<MessageWriter<CommandBarOpenRequest>>,
) {
    let triggered = choose_requests.read().count() + list_requests.read().count();
    if triggered == 0 {
        return;
    }
    picker_opened.write(BufferPickerOpenRequested);
    if let Some(ref mut writer) = command_bar_open {
        writer.write(CommandBarOpenRequest::default());
    }
}

fn contribute(
    trigger: On<CommandBarQueryChanged>,
    existing: Query<(Entity, &ChildOf), With<PasteBufferContribution>>,
    buffers: Query<(Entity, &Name, &Order, &PasteBufferContent), With<PasteBuffer>>,
    mut commands: Commands,
) {
    let request = trigger.event();
    for (entity, parent) in &existing {
        if parent.parent() == request.target {
            commands.entity(entity).despawn();
        }
    }
    let query = request.query.trim().to_ascii_lowercase();
    if !query.is_empty()
        && !query.starts_with("buf")
        && !query.starts_with("paste")
        && !query.starts_with('#')
        && !query.starts_with('=')
    {
        return;
    }
    let mut ordered: Vec<_> = buffers.iter().collect();
    ordered.sort_by_key(|(_, _, order, _)| order.0);
    for (rank_idx, (entity, name, _, content)) in ordered.into_iter().take(10).enumerate() {
        let preview = String::from(PasteBufferPreview(&content.0, 60));
        let subtitle = format!("{} bytes · {}", content.0.len(), preview);
        commands.spawn((
            Name::new(format!("Paste buffer row {}", name.as_str())),
            CommandBarContribution {
                row: CommandBarResultItem {
                    key: format!("paste_buffer:{}", name.as_str()),
                    leading: "[]".to_string(),
                    title: format!("Paste {}", name.as_str()),
                    subtitle,
                    ..Default::default()
                },
                rank: -50 + rank_idx as i32,
                close: true,
                ..Default::default()
            },
            PasteBufferContribution(entity),
            ChildOf(request.target),
        ));
    }
}

fn activate(
    trigger: On<ContributionActivated>,
    contributions: Query<&PasteBufferContribution>,
    mut paste_requests: MessageWriter<PasteBufferEntityRequest>,
) {
    if let Ok(contribution) = contributions.get(trigger.event().target) {
        paste_requests.write(PasteBufferEntityRequest {
            entity: contribution.0,
        });
    }
}

pub struct PasteBufferPreview<'a>(pub &'a str, pub usize);

impl From<PasteBufferPreview<'_>> for String {
    fn from(PasteBufferPreview(text, max_chars): PasteBufferPreview<'_>) -> Self {
        let mut out = Self::new();
        for ch in text.chars() {
            if out.chars().count() >= max_chars {
                out.push('…');
                break;
            }
            if ch == '\n' || ch == '\r' || ch == '\t' {
                out.push(' ');
            } else if !ch.is_control() {
                out.push(ch);
            }
        }
        out
    }
}

fn apply_osc52_clipboard(
    mut writes: PopulatedMessageReader<TerminalClipboardWrite>,
    If(process_index): If<Single<&TerminalProcessIndex>>,
    settings: Query<&TerminalSettings>,
) {
    let allowed = settings.iter().next().is_none_or(|t| t.osc52_clipboard);
    for write in writes.read() {
        if !allowed || write.text.is_empty() || write.text.len() > 1024 * 1024 {
            continue;
        }
        if process_index.by_process.contains_key(&write.process_id) {
            Clipboard::write(write.text.clone());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Terminal;
    use bevy_ecs::message::Messages;
    use vmux_contract::layout::stack::Stack;

    #[test]
    fn paste_buffer_stack_bounds_capacity_and_pastes_or_deletes_newest() {
        let mut app = App::new();
        app.add_plugins((
            (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
            PasteBufferPlugin,
        ))
        .add_message::<ServiceRequest>();
        let stack = app.world_mut().spawn(Stack::default()).id();
        let pid = ProcessId::default();
        app.world_mut()
            .spawn((Terminal, pid, KeyboardOwner, ChildOf(stack)));

        for i in 0..(MAX_PASTE_BUFFERS + 5) {
            app.world_mut().write_message(PushPasteBuffer {
                text: format!("clip-{i}"),
            });
            app.update();
        }

        let mut query = app
            .world_mut()
            .query_filtered::<(&Order, &PasteBufferContent), With<PasteBuffer>>();
        let mut items: Vec<(u32, String)> = query
            .iter(app.world())
            .map(|(order, content)| (order.0, content.0.clone()))
            .collect();
        items.sort_by_key(|(order, _)| *order);
        assert_eq!(items.len(), MAX_PASTE_BUFFERS);
        assert_eq!(items[0].1, format!("clip-{}", MAX_PASTE_BUFFERS + 4));

        app.world_mut().write_message(PasteBufferRequest);
        app.update();
        let sent: Vec<ServiceRequest> = app
            .world_mut()
            .resource_mut::<Messages<ServiceRequest>>()
            .drain()
            .collect();
        assert_eq!(sent.len(), 1);
        match &sent[0].0 {
            ClientMessage::ProcessInput { process_id, data } => {
                assert_eq!(*process_id, pid);
                let expected = format!("\x1b[200~clip-{}\x1b[201~", MAX_PASTE_BUFFERS + 4);
                assert_eq!(data, expected.as_bytes());
            }
            other => panic!("expected ProcessInput, got {other:?}"),
        }

        app.world_mut().write_message(DeleteBufferRequest);
        app.update();
        let mut query = app
            .world_mut()
            .query_filtered::<(&Order, &PasteBufferContent), With<PasteBuffer>>();
        let top = query
            .iter(app.world())
            .min_by_key(|(order, _)| order.0)
            .map(|(_, content)| content.0.clone());
        assert_eq!(
            top.as_deref(),
            Some(format!("clip-{}", MAX_PASTE_BUFFERS + 3).as_str())
        );
    }
}
