use bevy_app::App;
use bevy_ecs::prelude::*;
use bevy_math::{UVec2, Vec2};
use vmux_flex::{
    AlignItems, ComputedNode as FlexComputed, Display, FlexDirection, FlexPlugin, JustifyContent,
    LayoutContext, Node as FlexNode, PositionType, PrimaryViewport, UiRect, Val,
};

pub(super) struct TreeSpec {
    label: String,
    node: FlexNode,
    children: Vec<TreeSpec>,
}

impl TreeSpec {
    fn new(label: impl Into<String>, node: FlexNode) -> Self {
        Self {
            label: label.into(),
            node,
            children: Vec::new(),
        }
    }

    fn with(mut self, child: TreeSpec) -> Self {
        self.children.push(child);
        self
    }

    fn spawn(&self, world: &mut World, parent: Option<Entity>) -> Vec<Labelled> {
        let id = world.spawn(self.node.clone()).id();
        if let Some(parent) = parent {
            world.entity_mut(id).insert(ChildOf(parent));
        }
        let mut out = vec![Labelled {
            label: self.label.clone(),
            entity: id,
        }];
        for child in &self.children {
            out.extend(child.spawn(world, Some(id)));
        }
        out
    }
}

pub(super) struct Labelled {
    pub(super) label: String,
    pub(super) entity: Entity,
}

pub(super) struct Harness {
    pub(super) app: App,
    pub(super) nodes: Vec<Labelled>,
}

impl Harness {
    fn app(size: UVec2, scale_factor: f32) -> App {
        let mut app = App::new();
        app.add_plugins(FlexPlugin);
        app.world_mut().spawn((
            LayoutContext {
                physical_size: size.as_vec2(),
                scale_factor,
            },
            PrimaryViewport,
        ));

        app
    }

    pub(super) fn start(spec: &TreeSpec, size: UVec2, scale_factor: f32) -> Self {
        let mut app = Self::app(size, scale_factor);
        let nodes = spec.spawn(app.world_mut(), None);
        let mut harness = Self { app, nodes };
        harness.settle();
        harness
    }

    fn resize(&mut self, size: UVec2, scale_factor: f32) -> Step {
        let world = self.app.world_mut();
        let mut viewports = world.query_filtered::<&mut LayoutContext, With<PrimaryViewport>>();
        let mut viewport = viewports.single_mut(world).expect("primary viewport");
        viewport.physical_size = size.as_vec2();
        viewport.scale_factor = scale_factor;

        self.settle();
        self.step(&format!("resized to {}x{} @{scale_factor}", size.x, size.y))
    }

    fn settle(&mut self) {
        self.app.update();
    }

    fn assert_stable(&mut self, case: &str) {
        let before: Vec<Option<FlexComputed>> = self
            .nodes
            .iter()
            .map(|node| self.app.world().get::<FlexComputed>(node.entity).copied())
            .collect();
        self.app.update();
        for (node, was) in self.nodes.iter().zip(before) {
            let now = self.app.world().get::<FlexComputed>(node.entity).copied();
            assert_eq!(was, now, "{case} / {}: layout is not quiescent", node.label);
        }
    }

    fn mutate(&mut self, case: &str, edit: impl FnOnce(&mut World, &[Labelled])) -> Step {
        let nodes = std::mem::take(&mut self.nodes);
        edit(self.app.world_mut(), &nodes);
        self.nodes = nodes;
        self.settle();
        self.nodes
            .retain(|node| self.app.world().get_entity(node.entity).is_ok());
        self.step(case)
    }

    fn step(&mut self, case: &str) -> Step {
        self.assert_stable(case);
        Step {
            label: case.to_string(),
            rows: self.rows(),
        }
    }

    fn entity(&self, label: &str) -> Entity {
        self.nodes
            .iter()
            .find(|node| node.label == label)
            .unwrap_or_else(|| panic!("no node labelled {label}"))
            .entity
    }

    fn rows(&self) -> Vec<(String, Vec2, Vec2)> {
        let mut out = Vec::new();
        for node in &self.nodes {
            let computed = self
                .app
                .world()
                .get::<FlexComputed>(node.entity)
                .expect("computed");
            out.push((node.label.clone(), computed.size, computed.center));
        }
        out
    }

    pub(super) fn mutation_script() -> Vec<Step> {
        let mut steps = Vec::new();
        let spec = TreeSpec::new(
            "root",
            FlexNode {
                flex_direction: FlexDirection::Row,
                column_gap: Val::Px(6.0),
                ..fill()
            },
        )
        .with(TreeSpec::new("a", leaf(1.0)))
        .with(TreeSpec::new("b", leaf(1.0)).with(TreeSpec::new("b.child", leaf(1.0))));

        let mut harness = Harness::start(&spec, UVec2::new(1001, 667), 1.25);
        steps.push(harness.step("initial"));

        let a = harness.entity("a");
        let b = harness.entity("b");
        let b_child = harness.entity("b.child");
        let root = harness.entity("root");

        steps.push(harness.mutate("restyle grow", |world, _| {
            world.entity_mut(a).get_mut::<FlexNode>().unwrap().flex_grow = 2.5;
        }));

        steps.push(harness.mutate("hide a subtree", |world, _| {
            world.entity_mut(b).get_mut::<FlexNode>().unwrap().display = Display::None;
        }));

        steps.push(harness.mutate("show it again", |world, _| {
            world.entity_mut(b).get_mut::<FlexNode>().unwrap().display = Display::Flex;
        }));

        steps.push(harness.mutate("reparent a subtree", |world, _| {
            world.entity_mut(b_child).insert(ChildOf(a));
        }));

        steps.push(harness.mutate("add a child", |world, _| {
            world.spawn((leaf(1.0), ChildOf(root)));
        }));

        steps.push(
            harness.mutate("remove and reinsert Node in one frame", |world, _| {
                world.entity_mut(a).remove::<FlexNode>();
                world.entity_mut(a).insert(leaf(2.5));
            }),
        );

        steps.push(harness.mutate("despawn a subtree", |world, _| {
            world.entity_mut(b).despawn();
        }));

        steps.push(harness.resize(UVec2::new(1440, 900), 1.25));
        steps.push(harness.resize(UVec2::new(1440, 900), 2.0));

        steps
    }
}

pub(super) struct Step {
    pub(super) label: String,
    pub(super) rows: Vec<(String, Vec2, Vec2)>,
}

pub(super) const TARGETS: &[(UVec2, f32)] = &[
    (UVec2::new(1280, 800), 1.0),
    (UVec2::new(1200, 800), 2.0),
    (UVec2::new(1001, 667), 1.25),
    (UVec2::new(1440, 900), 1.5),
    (UVec2::new(2560, 1440), 2.0),
];

fn fill() -> FlexNode {
    FlexNode {
        width: Val::Percent(100.0),
        height: Val::Percent(100.0),
        ..Default::default()
    }
}

fn inset_zero() -> FlexNode {
    FlexNode {
        position_type: PositionType::Absolute,
        left: Val::ZERO,
        right: Val::ZERO,
        top: Val::ZERO,
        bottom: Val::ZERO,
        width: Val::Percent(100.0),
        height: Val::Percent(100.0),
        ..Default::default()
    }
}

fn leaf(grow: f32) -> FlexNode {
    FlexNode {
        flex_grow: grow,
        flex_basis: Val::ZERO,
        min_width: Val::ZERO,
        min_height: Val::ZERO,
        align_items: AlignItems::Stretch,
        justify_content: JustifyContent::Stretch,
        ..Default::default()
    }
}

pub(super) fn production_frame() -> TreeSpec {
    TreeSpec::new(
        "window",
        FlexNode {
            width: Val::Percent(100.0),
            height: Val::Percent(100.0),
            position_type: PositionType::Relative,
            flex_direction: FlexDirection::Row,
            padding: UiRect {
                left: Val::ZERO,
                top: Val::ZERO,
                right: Val::Px(8.0),
                bottom: Val::Px(8.0),
            },
            column_gap: Val::Px(6.0),
            ..Default::default()
        },
    )
    .with(TreeSpec::new(
        "sheet.left",
        FlexNode {
            width: Val::Px(260.0),
            height: Val::Percent(100.0),
            min_height: Val::ZERO,
            flex_shrink: 0.0,
            flex_direction: FlexDirection::Column,
            ..Default::default()
        },
    ))
    .with(
        TreeSpec::new(
            "main.column",
            FlexNode {
                flex_grow: 1.0,
                flex_basis: Val::ZERO,
                min_width: Val::ZERO,
                flex_direction: FlexDirection::Column,
                row_gap: Val::Px(6.0),
                ..Default::default()
            },
        )
        .with(TreeSpec::new(
            "header",
            FlexNode {
                width: Val::Percent(100.0),
                height: Val::Px(52.0),
                flex_shrink: 0.0,
                ..Default::default()
            },
        ))
        .with(
            TreeSpec::new(
                "main",
                FlexNode {
                    flex_grow: 1.0,
                    min_height: Val::ZERO,
                    ..Default::default()
                },
            )
            .with(
                TreeSpec::new("space", inset_zero()).with(
                    TreeSpec::new("tab", inset_zero()).with(
                        TreeSpec::new("pane.root", leaf(1.0)).with(
                            TreeSpec::new("stack", inset_zero())
                                .with(TreeSpec::new("surface", inset_zero())),
                        ),
                    ),
                ),
            ),
        ),
    )
    .with(TreeSpec::new(
        "sheet.right",
        FlexNode {
            position_type: PositionType::Absolute,
            right: Val::ZERO,
            top: Val::ZERO,
            bottom: Val::ZERO,
            width: Val::Px(320.0),
            display: Display::None,
            ..Default::default()
        },
    ))
    .with(TreeSpec::new(
        "layout.cef",
        FlexNode {
            position_type: PositionType::Absolute,
            left: Val::ZERO,
            top: Val::ZERO,
            width: Val::Percent(100.0),
            height: Val::Percent(100.0),
            ..Default::default()
        },
    ))
}

pub(super) struct GeneratedPaneRng(u64);

impl GeneratedPaneRng {
    pub(super) fn tree(seed: u64) -> TreeSpec {
        let mut rng = Self(
            seed.wrapping_mul(2862933555777941757)
                .wrapping_add(3037000493),
        );
        let depth = 1 + (rng.next() % 5) as u32;
        TreeSpec::new("root", fill()).with(rng.build(depth, "p".to_string(), true))
    }

    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1);
        self.0 >> 33
    }

    fn build(&mut self, depth: u32, path: String, row: bool) -> TreeSpec {
        const GROWS: [f32; 4] = [0.5, 1.0, 1.7, 3.0];
        let grow = GROWS[(self.next() % 4) as usize];
        if depth == 0 {
            return TreeSpec::new(path, leaf(grow));
        }
        let count = 2 + (self.next() % 3) as usize;
        let mut split = TreeSpec::new(
            path.clone(),
            FlexNode {
                flex_direction: if row {
                    FlexDirection::Row
                } else {
                    FlexDirection::Column
                },
                column_gap: Val::Px(6.0),
                row_gap: Val::Px(6.0),
                ..leaf(grow)
            },
        );
        for index in 0..count {
            split = split.with(self.build(depth - 1, format!("{path}.{index}"), !row));
        }
        split
    }
}

pub(super) fn edge_cases() -> Vec<(&'static str, TreeSpec, UVec2, f32)> {
    vec![
        (
            "one-pixel window",
            TreeSpec::new("root", fill()),
            UVec2::new(1, 1),
            1.0,
        ),
        (
            "display none subtree",
            TreeSpec::new("root", fill()).with(
                TreeSpec::new(
                    "hidden",
                    FlexNode {
                        display: Display::None,
                        ..fill()
                    },
                )
                .with(TreeSpec::new("hidden.child", fill())),
            ),
            UVec2::new(1280, 800),
            2.0,
        ),
        (
            "absolute inset zero inside padding",
            TreeSpec::new(
                "root",
                FlexNode {
                    padding: UiRect::all(Val::Px(11.0)),
                    ..fill()
                },
            )
            .with(TreeSpec::new("stack", inset_zero())),
            UVec2::new(1001, 667),
            1.5,
        ),
        (
            "absolute with width and three insets",
            TreeSpec::new("root", fill()).with(TreeSpec::new(
                "sheet",
                FlexNode {
                    position_type: PositionType::Absolute,
                    right: Val::ZERO,
                    top: Val::ZERO,
                    bottom: Val::ZERO,
                    width: Val::Px(321.0),
                    ..Default::default()
                },
            )),
            UVec2::new(1440, 900),
            1.25,
        ),
        (
            "no grow with auto basis",
            TreeSpec::new(
                "root",
                FlexNode {
                    flex_direction: FlexDirection::Row,
                    ..fill()
                },
            )
            .with(TreeSpec::new(
                "fixed",
                FlexNode {
                    flex_grow: 0.0,
                    width: Val::Px(137.0),
                    ..Default::default()
                },
            ))
            .with(TreeSpec::new("rest", leaf(1.0))),
            UVec2::new(1001, 667),
            1.25,
        ),
        (
            "bare default node",
            TreeSpec::new("root", FlexNode::default()),
            UVec2::new(1280, 800),
            2.0,
        ),
    ]
}
