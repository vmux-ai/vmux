use std::collections::BTreeSet;
use std::fmt::{self, Write as _};

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use serde_json::Value;

pub(super) use super::ActiveRoot as PlanFilter;
use super::io::fs::{Print, Written};
use super::io::process::{Capture, Captured, CapturedText};
use super::workflow::Node;
use super::{
    Completed, Context, IoEmit, IoRequest, LatestRead, ReadFilter, ReadRow, Sequence, Stage,
};
use crate::Settings;

mod materialize;
mod resolve;

pub(super) struct CiPlanPlugin;

impl bevy_app::Plugin for CiPlanPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((resolve::ResolvePlugin, materialize::MaterializePlugin))
            .configure_sets(
                Update,
                (PlanStep::Resolve, PlanStep::Output, PlanStep::Materialize)
                    .chain()
                    .in_set(Stage::Step),
            )
            .add_systems(
                Update,
                (presentation_start, presentation_compare, emit)
                    .chain()
                    .in_set(PlanStep::Output),
            );
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum PlanStep {
    Resolve,
    Output,
    Materialize,
}

#[derive(Component, Default)]
#[require(Phase)]
pub(super) struct Plan {
    pub(super) repository: String,
    pub(super) checkout: String,
    pub(super) head: String,
    pub(super) base: String,
    pub(super) supplied_base: String,
    pub(super) base_branch: String,
    pub(super) tip: String,
    pub(super) tree: String,
    pub(super) release: bool,
    pub(super) presentation_only: bool,
}
pub(super) struct GitSha;

impl TryFrom<&str> for GitSha {
    type Error = String;

    fn try_from(value: &str) -> Result<Self, Self::Error> {
        if value.len() != 40
            || !value
                .bytes()
                .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
        {
            return Err("Invalid CI Git object identifier".into());
        }
        Ok(Self)
    }
}

struct NormalizedWorkflow(Node);

impl TryFrom<(&Node, &[String])> for NormalizedWorkflow {
    type Error = String;

    fn try_from((node, path): (&Node, &[String])) -> Result<Self, Self::Error> {
        match node {
            Node::Scalar { .. } => Ok(Self(node.clone())),
            Node::Sequence(children) => {
                let mut result = Vec::new();
                for (index, child) in children.iter().enumerate() {
                    let mut path = path.to_vec();
                    path.push(index.to_string());
                    result.push(Self::try_from((child, path.as_slice()))?.0);
                }
                Ok(Self(Node::Sequence(result)))
            }
            Node::Mapping(children) => {
                if children.len() % 2 != 0 {
                    return Err("Incomplete YAML mapping".into());
                }
                let mut names = BTreeSet::new();
                let mut result = Vec::new();
                for pair in children.chunks_exact(2) {
                    let name = <&str>::try_from(&pair[0])?;
                    if !names.insert(name) {
                        return Err("Duplicate YAML mapping key".into());
                    }
                    if name == "name"
                        && path.len() == 2
                        && path[0] == "jobs"
                        && matches!(path[1].as_str(), "plan" | "changes" | "ci")
                    {
                        match &pair[1] {
                            Node::Scalar { value, tag, .. }
                                if tag == "None" && !value.contains("${{") =>
                            {
                                continue;
                            }
                            _ => return Err("Orchestration names must be literal scalars".into()),
                        }
                    }
                    let mut child_path = path.to_vec();
                    child_path.push(name.into());
                    result.push(pair[0].clone());
                    result.push(Self::try_from((&pair[1], child_path.as_slice()))?.0);
                }
                Ok(Self(Node::Mapping(result)))
            }
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct EquivalentWorkflow(pub(super) bool);

impl From<(&str, &str)> for EquivalentWorkflow {
    fn from((before, after): (&str, &str)) -> Self {
        let before = match Node::try_from(before)
            .and_then(|node| NormalizedWorkflow::try_from((&node, [].as_slice())))
        {
            Ok(value) => value.0,
            Err(_) => return Self(false),
        };
        let after = match Node::try_from(after)
            .and_then(|node| NormalizedWorkflow::try_from((&node, [].as_slice())))
        {
            Ok(value) => value.0,
            Err(_) => return Self(false),
        };
        Self(before == after)
    }
}

pub(super) struct PullRequestSpec {
    pub(super) head: String,
    pub(super) supplied_base: String,
    pub(super) base_branch: String,
}

impl TryFrom<&Value> for PullRequestSpec {
    type Error = String;

    fn try_from(payload: &Value) -> Result<Self, Self::Error> {
        let pull = payload.get("pull_request").ok_or("Missing PR event")?;
        let head = pull
            .pointer("/head/sha")
            .and_then(Value::as_str)
            .ok_or("Missing PR head")?;
        let base = pull
            .pointer("/base/sha")
            .and_then(Value::as_str)
            .ok_or("Missing PR base")?;
        let branch = pull
            .pointer("/base/ref")
            .and_then(Value::as_str)
            .ok_or("Missing PR target")?;
        GitSha::try_from(head)?;
        GitSha::try_from(base)?;
        if branch.is_empty() || branch.bytes().any(|byte| byte.is_ascii_control()) {
            return Err("Invalid PR target".into());
        }
        Ok(Self {
            head: head.into(),
            supplied_base: base.into(),
            base_branch: branch.into(),
        })
    }
}

pub(super) struct WorkspaceVersion(pub(super) String);

impl TryFrom<&str> for WorkspaceVersion {
    type Error = String;

    fn try_from(source: &str) -> Result<Self, Self::Error> {
        let manifest: toml::Value = toml::from_str(source).map_err(|error| error.to_string())?;
        let value = manifest
            .get("workspace")
            .and_then(|value| value.get("package"))
            .and_then(|value| value.get("version"))
            .and_then(toml::Value::as_str)
            .ok_or("Missing CI workspace version")?;
        Ok(Self(value.into()))
    }
}

#[derive(Clone, Copy)]
pub(super) struct UrlSegment<'a>(pub(super) &'a str);

impl From<UrlSegment<'_>> for String {
    fn from(segment: UrlSegment<'_>) -> Self {
        let mut encoded = String::with_capacity(segment.0.len());
        for byte in segment.0.bytes() {
            if byte.is_ascii_alphanumeric() || b"-_.~".contains(&byte) {
                encoded.push(byte as char);
            } else {
                let _ = write!(encoded, "%{byte:02X}");
            }
        }
        encoded
    }
}

impl fmt::Display for Plan {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "head={}\nbase={}\ntree={}\nrelease={}\npresentation_only={}\n",
            self.head, self.base, self.tree, self.release, self.presentation_only
        )
    }
}

#[derive(Component, Default, Clone, Copy, PartialEq, Eq)]
pub(super) enum Phase {
    #[default]
    Event,
    Parents,
    Tip,
    Fetch,
    Ancestry,
    Merge,
    Presentation,
    Comparing,
    Emit,
    Printed,
}

#[derive(bevy_ecs::query::QueryData)]
#[query_data(mutable)]
pub(super) struct PlanRow {
    pub(super) entity: Entity,
    pub(super) context: &'static Context,
    pub(super) settings: &'static Settings,
    pub(super) plan: &'static mut Plan,
    pub(super) phase: &'static mut Phase,
    pub(super) sequence: &'static mut Sequence,
}

#[derive(Component)]
struct PrintSlot;

#[derive(Component)]
struct ChangedSlot;

#[derive(Component)]
struct BeforeModeSlot;

#[derive(Component)]
struct AfterModeSlot;

#[derive(Component)]
struct BeforeWorkflowSlot;

#[derive(Component)]
struct AfterWorkflowSlot;

fn presentation_start(mut plans: Query<PlanRow, PlanFilter>, mut commands: Commands) {
    for mut row in &mut plans {
        if *row.phase != Phase::Presentation {
            continue;
        }
        let file = ".github/workflows/ci.yml";
        commands.spawn(IoRequest::from((
            row.entity,
            &mut *row.sequence,
            Capture::from((
                &row.context.root,
                &row.settings.0,
                &[
                    "diff",
                    "--name-only",
                    "--no-renames",
                    "-z",
                    &row.plan.base,
                    &row.plan.tree,
                    "--",
                ],
            )),
            ChangedSlot,
        )));
        commands.spawn(IoRequest::from((
            row.entity,
            &mut *row.sequence,
            Capture::from((
                &row.context.root,
                &row.settings.0,
                &["ls-tree", &row.plan.base, "--", file],
            )),
            BeforeModeSlot,
        )));
        commands.spawn(IoRequest::from((
            row.entity,
            &mut *row.sequence,
            Capture::from((
                &row.context.root,
                &row.settings.0,
                &["ls-tree", &row.plan.tree, "--", file],
            )),
            AfterModeSlot,
        )));
        commands.spawn(IoRequest::from((
            row.entity,
            &mut *row.sequence,
            Capture::from((
                &row.context.root,
                &row.settings.0,
                &["show", &format!("{}:{file}", row.plan.base)],
            )),
            BeforeWorkflowSlot,
        )));
        commands.spawn(IoRequest::from((
            row.entity,
            &mut *row.sequence,
            Capture::from((
                &row.context.root,
                &row.settings.0,
                &["show", &format!("{}:{file}", row.plan.tree)],
            )),
            AfterWorkflowSlot,
        )));
        *row.phase = Phase::Comparing;
    }
}

fn presentation_compare(
    mut plans: Query<PlanRow, PlanFilter>,
    changed_slot_captured: Query<ReadRow<Captured>, ReadFilter<ChangedSlot>>,
    before_mode_slot_captured: Query<ReadRow<Captured>, ReadFilter<BeforeModeSlot>>,
    after_mode_slot_captured: Query<ReadRow<Captured>, ReadFilter<AfterModeSlot>>,
    before_workflow_slot_captured: Query<ReadRow<Captured>, ReadFilter<BeforeWorkflowSlot>>,
    after_workflow_slot_captured: Query<ReadRow<Captured>, ReadFilter<AfterWorkflowSlot>>,
) {
    for mut row in &mut plans {
        if *row.phase != Phase::Comparing {
            continue;
        }
        let Some(changed) = LatestRead::from((&changed_slot_captured, row.entity))
            .0
            .map(|c| CapturedText::try_from(c).map(|text| text.0))
        else {
            continue;
        };
        let Some(before_mode) = LatestRead::from((&before_mode_slot_captured, row.entity))
            .0
            .map(|c| CapturedText::try_from(c).map(|text| text.0))
        else {
            continue;
        };
        let Some(after_mode) = LatestRead::from((&after_mode_slot_captured, row.entity))
            .0
            .map(|c| CapturedText::try_from(c).map(|text| text.0))
        else {
            continue;
        };
        let Some(before) = LatestRead::from((&before_workflow_slot_captured, row.entity))
            .0
            .map(|c| CapturedText::try_from(c).map(|text| text.0))
        else {
            continue;
        };
        let Some(after) = LatestRead::from((&after_workflow_slot_captured, row.entity))
            .0
            .map(|c| CapturedText::try_from(c).map(|text| text.0))
        else {
            continue;
        };
        row.plan.presentation_only = changed
            .is_ok_and(|value| value == ".github/workflows/ci.yml\0")
            && before_mode.is_ok_and(|value| value.starts_with("100644 blob "))
            && after_mode.is_ok_and(|value| value.starts_with("100644 blob "));
        if row.plan.presentation_only {
            row.plan.presentation_only = match (before, after) {
                (Ok(before), Ok(after)) => EquivalentWorkflow::from((before, after)).0,
                _ => false,
            };
        }
        *row.phase = Phase::Emit;
    }
}

fn emit(
    mut plans: Query<PlanRow, PlanFilter>,
    print_slot_written: Query<ReadRow<Written>, ReadFilter<PrintSlot>>,
    mut commands: Commands,
) {
    for mut row in &mut plans {
        if *row.phase == Phase::Emit {
            commands.spawn(IoEmit::from((
                row.entity,
                &mut *row.sequence,
                Print(row.plan.to_string().into_bytes()),
                PrintSlot,
            )));
            *row.phase = Phase::Printed;
        } else if *row.phase == Phase::Printed
            && LatestRead::from((&print_slot_written, row.entity))
                .0
                .is_some()
        {
            commands.entity(row.entity).insert(Completed(Ok(0)));
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use serde_json::json;

    use crate::ci::runtime::tests::Fixture;
    #[test]
    fn merge_parents_and_tree_are_verified_and_checkout_is_deterministic() {
        let mut fixture = Fixture::new();
        let base = fixture.git(&["rev-parse", "HEAD"]);
        fixture.git(&["checkout", "-qb", "feature"]);
        fixture.write("feature.txt", "head");
        let head = fixture.commit();
        fixture.git(&["checkout", "--detach", &base]);
        fixture.git(&["merge", "--no-ff", "-m", "Merge", &head]);
        let checkout = fixture.git(&["rev-parse", "HEAD"]);
        let tree = fixture.git(&["rev-parse", "HEAD^{tree}"]);
        fixture . json ("event.json" , & json ! ({ "pull_request" : { "head" : { "sha" : head } , "base" : { "sha" : base , "ref" : "main" } } }) ,) ;
        fixture.environment.values.insert(
            ("GITHUB_EVENT_PATH").into(),
            (fixture.root().join("event.json").as_os_str()).into(),
        );
        fixture
            .environment
            .values
            .insert(("GITHUB_SHA").into(), (&checkout).into());
        fixture
            .environment
            .values
            .insert(("GIT_DIR").into(), ("/unrelated/git").into());
        let outputs = Fixture::outputs(&fixture.run("plan", &[]).unwrap());
        assert_eq!(outputs["base"], base);
        assert_eq!(outputs["head"], head);
        assert_eq!(outputs["tree"], tree);
        assert_eq!(outputs["release"], "false");
        fixture
            .environment
            .values
            .insert(("VMUX_CI_BASE").into(), (&base).into());
        fixture
            .environment
            .values
            .insert(("VMUX_CI_HEAD").into(), (&head).into());
        fixture
            .environment
            .values
            .insert(("VMUX_CI_TREE").into(), (&tree).into());
        fixture.run("checkout", &[]).unwrap();
        let first = fixture.git(&["rev-parse", "HEAD"]);
        assert_eq!(fixture.git(&["rev-parse", "HEAD^{tree}"]), tree);
        fixture.run("checkout", &[]).unwrap();
        assert_eq!(fixture.git(&["rev-parse", "HEAD"]), first);
        fixture
            .environment
            .values
            .insert(("GITHUB_SHA").into(), (&head).into());
        assert!(
            fixture
                .run("plan", &[])
                .unwrap_err()
                .contains("merge parents")
        );
    }
    #[test]
    fn an_advanced_merge_base_must_remain_on_the_actual_target_branch() {
        let mut fixture = Fixture::new();
        let supplied = fixture.git(&["rev-parse", "HEAD"]);
        fixture.git(&["checkout", "-qb", "feature"]);
        fixture.write("feature.txt", "head");
        let head = fixture.commit();
        fixture.git(&["checkout", "--detach", &supplied]);
        fixture.write("base.txt", "advanced");
        let base = fixture.commit();
        fixture.git(&["merge", "--no-ff", "-m", "Merge", &head]);
        fixture.git(&["remote", "add", "origin", fixture.root().to_str().unwrap()]);
        fixture . json ("event.json" , & json ! ({ "pull_request" : { "head" : { "sha" : head } , "base" : { "sha" : supplied , "ref" : "release/staging" } } })) ;
        fixture.environment.values.insert(
            ("GITHUB_EVENT_PATH").into(),
            (fixture.root().join("event.json").as_os_str()).into(),
        );
        fixture.environment.values.insert(
            ("GITHUB_SHA").into(),
            (fixture.git(&["rev-parse", "HEAD"])).into(),
        );
        fixture . mock_gh (& format ! ("#!/bin/sh\nprintf '%s\\n' \"$2\" > api-url\necho '{{\"commit\":{{\"sha\":\"{base}\"}}}}'\n")) ;
        assert_eq!(
            Fixture::outputs(&fixture.run("plan", &[]).unwrap())["base"],
            base
        );
        assert_eq!(
            fs::read_to_string(fixture.root().join("api-url"))
                .unwrap()
                .trim(),
            "repos/fixture/repository/branches/release%2Fstaging"
        );
        fixture.mock_gh(&format!(
            "#!/bin/sh\necho '{{\"commit\":{{\"sha\":\"{head}\"}}}}'\n"
        ));
        assert!(fixture.run("plan", &[]).unwrap_err().contains("ancestry"));
    }
    #[test]
    fn stacked_merge_parents_require_the_actual_target_tree() {
        for foreign_changes in [false, true] {
            let mut fixture = Fixture::new();
            let main = fixture.git(&["rev-parse", "HEAD"]);
            fixture.git(&["checkout", "-qb", "base"]);
            fixture.write("base.txt", "parent feature");
            let base = fixture.commit();
            fixture.git(&["checkout", "-qb", "feature"]);
            fixture.write("feature.txt", "dependent feature");
            let head = fixture.commit();
            fixture.git(&["checkout", "--detach", &main]);
            fixture.git(&["merge", "--no-ff", "-m", "Virtual parent", &base]);
            if foreign_changes {
                fixture.write("foreign.txt", "outside the target branch");
                fixture.commit();
            }
            let virtual_base = fixture.git(&["rev-parse", "HEAD"]);
            fixture.git(&["merge", "--no-ff", "-m", "Dependent merge", &head]);
            let checkout = fixture.git(&["rev-parse", "HEAD"]);
            let tree = fixture.git(&["rev-parse", "HEAD^{tree}"]);
            fixture.git(&["remote", "add", "origin", fixture.root().to_str().unwrap()]);
            fixture.json(
                "event.json",
                &json!({"pull_request": {"head": {"sha": head}, "base": {"sha": base, "ref": "base"}}}),
            );
            fixture.environment.values.insert(
                ("GITHUB_EVENT_PATH").into(),
                (fixture.root().join("event.json").as_os_str()).into(),
            );
            fixture
                .environment
                .values
                .insert(("GITHUB_SHA").into(), (&checkout).into());
            fixture.mock_gh(&format!(
                "#!/bin/sh\necho '{{\"commit\":{{\"sha\":\"{base}\"}}}}'\n"
            ));
            let result = fixture.run("plan", &[]);
            if foreign_changes {
                assert!(result.unwrap_err().contains("ancestry"));
            } else {
                let outputs = Fixture::outputs(&result.unwrap());
                assert_eq!(outputs["base"], base);
                assert_eq!(outputs["tree"], tree);
                fixture.git(&[
                    "clone",
                    "--no-local",
                    "--single-branch",
                    "--branch",
                    "base",
                    fixture.root().to_str().unwrap(),
                    "fresh",
                ]);
                fixture.git(&["-C", "fresh", "fetch", "origin", &head]);
                let history = fixture.git(&["-C", "fresh", "rev-list", "--all", "FETCH_HEAD"]);
                assert!(!history.lines().any(|commit| commit == virtual_base));
                let computed = fixture.git(&[
                    "-C",
                    "fresh",
                    "merge-tree",
                    "--write-tree",
                    &outputs["base"],
                    &outputs["head"],
                ]);
                assert_eq!(computed.lines().next(), Some(tree.as_str()));
            }
        }
    }
    #[test]
    fn workflow_names_only_skip_when_regular_blobs_and_execution_match() {
        for executable in [false, true] {
            let mut fixture = Fixture::new();
            let base = fixture.git(&["rev-parse", "HEAD"]);
            fixture.git(&["checkout", "-qb", "feature"]);
            let path = fixture.root().join(".github/workflows/ci.yml");
            let source = fs::read_to_string(&path).unwrap();
            fixture.write(
                ".github/workflows/ci.yml",
                source.replace(
                    if executable {
                        "run: true"
                    } else {
                        "name: Results"
                    },
                    if executable {
                        "run: false"
                    } else {
                        "name: Check Results"
                    },
                ),
            );
            let head = fixture.commit();
            fixture.git(&["checkout", "--detach", &base]);
            fixture.git(&["merge", "--no-ff", "-m", "Merge", &head]);
            fixture . json ("event.json" , & json ! ({ "pull_request" : { "head" : { "sha" : head } , "base" : { "sha" : base , "ref" : "main" } } })) ;
            fixture.environment.values.insert(
                ("GITHUB_EVENT_PATH").into(),
                (fixture.root().join("event.json").as_os_str()).into(),
            );
            fixture.environment.values.insert(
                ("GITHUB_SHA").into(),
                (fixture.git(&["rev-parse", "HEAD"])).into(),
            );
            let output = Fixture::outputs(&fixture.run("plan", &[]).unwrap());
            assert_eq!(output["presentation_only"], (!executable).to_string());
        }
    }
}
