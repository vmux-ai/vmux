#[cfg(feature = "geometry")]
use bevy_app::PostUpdate;
use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use bevy_reflect::Reflect;
use vmux_ecs::types::TypesPlugin;

#[vmux_ecs::types(SidePanel, SidePanelEdge, SidePanelMode, SidePanelOpen, SidePanelSize)]
pub struct SidePanelPlugin;

impl Plugin for SidePanelPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(TypesPlugin::<Self>::default())
            .add_message::<ToggleSidePanel>()
            .add_message::<SetSidePanelOpen>()
            .add_message::<ResizeSidePanel>()
            .add_message::<SetSidePanelMode>()
            .add_message::<SidePanelChanged>()
            .configure_sets(
                Update,
                (SidePanelSet::Apply, SidePanelSet::AfterApply).chain(),
            )
            .add_systems(
                Update,
                (toggle, set_open, resize, set_mode)
                    .chain()
                    .in_set(SidePanelSet::Apply),
            );
        #[cfg(feature = "geometry")]
        app.configure_sets(
            PostUpdate,
            SidePanelSet::SyncFlex.before(vmux_flex::LayoutSystems::Layout),
        )
        .add_systems(PostUpdate, sync_flex_node.in_set(SidePanelSet::SyncFlex));
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SidePanelSet {
    Apply,
    AfterApply,
    #[cfg(feature = "geometry")]
    SyncFlex,
}

#[derive(Component, Reflect, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[reflect(Component)]
pub struct SidePanel;

#[derive(Component, Reflect, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[reflect(Component)]
pub enum SidePanelEdge {
    #[default]
    Left,
    Right,
    Bottom,
}

#[derive(Component, Reflect, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[reflect(Component)]
pub enum SidePanelMode {
    #[default]
    Docked,
    Overlay,
}

#[derive(Component, Reflect, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[reflect(Component)]
pub struct SidePanelOpen(pub bool);

#[derive(Component, Reflect, Clone, Copy, Debug, PartialEq)]
#[reflect(Component)]
pub struct SidePanelSize {
    pub current: f32,
    pub min: f32,
    pub max: f32,
}

impl Default for SidePanelSize {
    fn default() -> Self {
        Self {
            current: 260.0,
            min: 180.0,
            max: 560.0,
        }
    }
}

#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct ToggleSidePanel {
    pub panel: Entity,
}

#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct SetSidePanelOpen {
    pub panel: Entity,
    pub open: bool,
}

#[derive(Message, Clone, Copy, Debug, PartialEq)]
pub struct ResizeSidePanel {
    pub panel: Entity,
    pub size: f32,
}

#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct SetSidePanelMode {
    pub panel: Entity,
    pub mode: SidePanelMode,
}

#[derive(Message, Clone, Copy, Debug, PartialEq)]
pub struct SidePanelChanged {
    pub panel: Entity,
    pub open: bool,
    pub size: f32,
    pub mode: SidePanelMode,
}

fn toggle(
    mut requests: PopulatedMessageReader<ToggleSidePanel>,
    mut panels: Query<(&mut SidePanelOpen, &SidePanelSize, &SidePanelMode), With<SidePanel>>,
    mut changed: MessageWriter<SidePanelChanged>,
) {
    for request in requests.read() {
        let Ok((mut open, size, mode)) = panels.get_mut(request.panel) else {
            continue;
        };
        open.0 = !open.0;
        changed.write(SidePanelChanged {
            panel: request.panel,
            open: open.0,
            size: size.current,
            mode: *mode,
        });
    }
}

fn set_open(
    mut requests: PopulatedMessageReader<SetSidePanelOpen>,
    mut panels: Query<(&mut SidePanelOpen, &SidePanelSize, &SidePanelMode), With<SidePanel>>,
    mut changed: MessageWriter<SidePanelChanged>,
) {
    for request in requests.read() {
        let Ok((mut open, size, mode)) = panels.get_mut(request.panel) else {
            continue;
        };
        if open.0 == request.open {
            continue;
        }
        open.0 = request.open;
        changed.write(SidePanelChanged {
            panel: request.panel,
            open: open.0,
            size: size.current,
            mode: *mode,
        });
    }
}

fn resize(
    mut requests: PopulatedMessageReader<ResizeSidePanel>,
    mut panels: Query<(&SidePanelOpen, &mut SidePanelSize, &SidePanelMode), With<SidePanel>>,
    mut changed: MessageWriter<SidePanelChanged>,
) {
    for request in requests.read() {
        let Ok((open, mut size, mode)) = panels.get_mut(request.panel) else {
            continue;
        };
        let min = size.min.max(0.0);
        let max = size.max.max(min);
        let clamped = request.size.clamp(min, max);
        if (size.current - clamped).abs() <= f32::EPSILON {
            continue;
        }
        size.current = clamped;
        changed.write(SidePanelChanged {
            panel: request.panel,
            open: open.0,
            size: size.current,
            mode: *mode,
        });
    }
}

fn set_mode(
    mut requests: PopulatedMessageReader<SetSidePanelMode>,
    mut panels: Query<(&SidePanelOpen, &SidePanelSize, &mut SidePanelMode), With<SidePanel>>,
    mut changed: MessageWriter<SidePanelChanged>,
) {
    for request in requests.read() {
        let Ok((open, size, mut mode)) = panels.get_mut(request.panel) else {
            continue;
        };
        if *mode == request.mode {
            continue;
        }
        *mode = request.mode;
        changed.write(SidePanelChanged {
            panel: request.panel,
            open: open.0,
            size: size.current,
            mode: *mode,
        });
    }
}

#[cfg(feature = "geometry")]
fn sync_flex_node(
    mut panels: Populated<
        (
            &SidePanelEdge,
            &SidePanelMode,
            &SidePanelOpen,
            &SidePanelSize,
            &mut vmux_flex::Node,
        ),
        (
            With<SidePanel>,
            Or<(
                Changed<SidePanelEdge>,
                Changed<SidePanelMode>,
                Changed<SidePanelOpen>,
                Changed<SidePanelSize>,
            )>,
        ),
    >,
) {
    for (edge, mode, open, size, mut node) in &mut panels {
        node.display = if open.0 {
            vmux_flex::Display::Flex
        } else {
            vmux_flex::Display::None
        };
        node.position_type = match mode {
            SidePanelMode::Docked => vmux_flex::PositionType::Relative,
            SidePanelMode::Overlay => vmux_flex::PositionType::Absolute,
        };
        node.left = vmux_flex::Val::Auto;
        node.right = vmux_flex::Val::Auto;
        node.top = vmux_flex::Val::Auto;
        node.bottom = vmux_flex::Val::Auto;
        match edge {
            SidePanelEdge::Left => {
                node.width = vmux_flex::Val::Px(size.current);
                node.height = vmux_flex::Val::Percent(100.0);
                if *mode == SidePanelMode::Overlay {
                    node.left = vmux_flex::Val::Px(0.0);
                    node.top = vmux_flex::Val::Px(0.0);
                }
            }
            SidePanelEdge::Right => {
                node.width = vmux_flex::Val::Px(size.current);
                node.height = vmux_flex::Val::Percent(100.0);
                if *mode == SidePanelMode::Overlay {
                    node.right = vmux_flex::Val::Px(0.0);
                    node.top = vmux_flex::Val::Px(0.0);
                }
            }
            SidePanelEdge::Bottom => {
                node.width = vmux_flex::Val::Percent(100.0);
                node.height = vmux_flex::Val::Px(size.current);
                if *mode == SidePanelMode::Overlay {
                    node.left = vmux_flex::Val::Px(0.0);
                    node.bottom = vmux_flex::Val::Px(0.0);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use vmux_ecs::time::TimePlugin;

    use super::*;

    #[test]
    fn side_panel_toggle_clamped_resize_and_mode_switch_emit_changes() {
        let mut app = App::new();
        app.add_plugins((TimePlugin, SidePanelPlugin));
        let panel = app
            .world_mut()
            .spawn((
                SidePanel,
                SidePanelEdge::Left,
                SidePanelMode::Docked,
                SidePanelOpen(false),
                SidePanelSize {
                    current: 240.0,
                    min: 160.0,
                    max: 420.0,
                },
            ))
            .id();

        app.world_mut().write_message(ToggleSidePanel { panel });
        app.world_mut()
            .write_message(ResizeSidePanel { panel, size: 900.0 });
        app.world_mut().write_message(SetSidePanelMode {
            panel,
            mode: SidePanelMode::Overlay,
        });
        app.update();

        assert!(app.world().get::<SidePanelOpen>(panel).unwrap().0);
        assert_eq!(
            app.world().get::<SidePanelSize>(panel).unwrap().current,
            420.0
        );
        assert_eq!(
            *app.world().get::<SidePanelMode>(panel).unwrap(),
            SidePanelMode::Overlay
        );
        let events: Vec<_> = app
            .world_mut()
            .resource_mut::<Messages<SidePanelChanged>>()
            .drain()
            .collect();
        assert_eq!(events.len(), 3);
        assert_eq!(events[2].mode, SidePanelMode::Overlay);
    }
}
