use super::{ActiveRoot, CiStepInvocation, CiStepInvocationItem};
use super::{
    Completed, Context, EnvText, ForwardArgs, IoEmit, IoRequest, LatestRead, Sequence, Stage,
};
use crate::Settings;
use crate::ci::runtime::io::fs::{Print, Written};
use crate::ci::runtime::io::process::{Capture, Captured, CapturedText};
use crate::environment::EnvVar;
use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};

pub(super) struct CiRetentionPlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Phase {
    Inventory,
    Prune,
}

impl bevy_app::Plugin for CiRetentionPlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (Phase::Inventory, Phase::Prune).chain().in_set(Stage::Step),
        )
        .add_systems(
            Update,
            (start, verify_closed, collect)
                .chain()
                .in_set(Phase::Inventory),
        )
        .add_systems(Update, (plan, delete, finish).chain().in_set(Phase::Prune));
    }
}

#[derive(Component)]
struct Retention {
    repository: String,
    apply: bool,
    closed_pr: Option<u64>,
    page: u32,
    total: Option<u64>,
    current: Option<Entity>,
}

#[derive(Component, Deserialize)]
struct Entry {
    id: u64,
    key: String,
    #[serde(rename = "ref")]
    reference: String,
    created_at: String,
    last_accessed_at: String,
    size_in_bytes: u64,
}

struct CacheGroup(Option<String>);

impl From<&Entry> for CacheGroup {
    fn from(entry: &Entry) -> Self {
        if !entry.key.starts_with("vmux-source-v4-") {
            return Self(None);
        }
        let Some((prefix, sha)) = entry.key.rsplit_once('-') else {
            return Self(None);
        };
        let Some((prefix, inputs)) = prefix.rsplit_once('-') else {
            return Self(None);
        };
        let Some((_, compiler)) = prefix.rsplit_once('-') else {
            return Self(None);
        };
        for (value, length) in [(sha, 40), (inputs, 64), (compiler, 64)] {
            if value.len() != length
                || !value
                    .bytes()
                    .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
            {
                return Self(None);
            }
        }
        Self(Some(prefix.into()))
    }
}

#[derive(Component)]
struct EntryOwner(Entity);
#[derive(Component)]
struct Ready;
#[derive(Component)]
struct Listed;
#[derive(Component)]
struct Planned;
#[derive(Component)]
struct Prunable;
#[derive(Component)]
struct Deleted;
#[derive(Component)]
struct PullSlot;
#[derive(Component)]
struct ListSlot;
#[derive(Component)]
struct DeleteSlot;
#[derive(Component)]
struct PrintSlot;

fn start(
    mut requests: Query<'_, '_, CiStepInvocation, (ActiveRoot, Without<Retention>)>,
    mut commands: Commands,
) {
    for CiStepInvocationItem {
        entity,
        invocation,
        context,
        settings,
        mut sequence,
    } in &mut requests
    {
        if !(invocation.command == "dx.ci.cache-prune") {
            continue;
        }
        let apply = match ForwardArgs::from(invocation).0 {
            [] => false,
            [value] if value == "--apply" => true,
            _ => {
                commands
                    .entity(entity)
                    .insert(Completed::from("cache-prune accepts only --apply"));
                continue;
            }
        };
        let repository = match EnvText::try_from((&settings.0, "GITHUB_REPOSITORY")) {
            Ok(value) => value.0,
            Err(error) => {
                commands.entity(entity).insert(Completed::from(error));
                continue;
            }
        };
        let parts: Vec<_> = repository.split('/').collect();
        if parts.len() != 2
            || parts.iter().any(|part| {
                part.is_empty()
                    || !part
                        .bytes()
                        .all(|byte| byte.is_ascii_alphanumeric() || b"_.-".contains(&byte))
            })
        {
            commands
                .entity(entity)
                .insert(Completed::from("Invalid cache repository"));
            continue;
        }
        let closed_pr = match EnvVar::from((&settings.0, "VMUX_CACHE_CLOSED_PR")).0 {
            None => None,
            Some(value) if value.is_empty() => None,
            Some(value) => match value
                .to_str()
                .and_then(|value| value.parse::<u64>().ok())
                .filter(|value| *value > 0)
            {
                Some(value) => Some(value),
                None => {
                    commands
                        .entity(entity)
                        .insert(Completed::from("Invalid closed PR number"));
                    continue;
                }
            },
        };
        if let Some(number) = closed_pr {
            commands.spawn(IoRequest::from((
                entity,
                &mut *sequence,
                Capture::from((
                    &context.root,
                    &settings.0,
                    "gh",
                    &["api", &format!("repos/{repository}/pulls/{number}")],
                )),
                PullSlot,
            )));
        } else {
            commands.entity(entity).insert(Ready);
        }
        commands.entity(entity).insert(Retention {
            repository,
            apply,
            closed_pr,
            page: 0,
            total: None,
            current: None,
        });
    }
}

fn verify_closed(
    requests: Query<'_, '_, (Entity, &'static Retention), (ActiveRoot, Without<Ready>)>,
    results: Query<super::ReadRow<Captured>, super::ReadFilter<PullSlot>>,
    mut commands: Commands,
) {
    for (entity, retention) in &requests {
        let Some(output) = LatestRead::from((&results, entity)).0 else {
            continue;
        };
        let pull: serde_json::Value = match CapturedText::try_from(output)
            .and_then(|text| serde_json::from_str(text.0).map_err(|error| error.to_string()))
        {
            Ok(value) => value,
            Err(error) => {
                commands.entity(entity).insert(Completed::from(error));
                continue;
            }
        };
        if pull["number"].as_u64() != retention.closed_pr
            || pull["state"].as_str() != Some("closed")
        {
            commands
                .entity(entity)
                .insert(Completed::from("PR is not closed; caches retained"));
            continue;
        }
        commands.entity(entity).insert(Ready);
    }
}

fn collect(
    mut requests: Query<
        '_,
        '_,
        (
            Entity,
            &'static Context,
            &'static Settings,
            &'static mut Retention,
            &'static mut Sequence,
        ),
        (ActiveRoot, With<Ready>, Without<Listed>),
    >,
    entries: Query<'_, '_, (&'static EntryOwner, &'static Entry)>,
    results: Query<super::ReadRow<Captured>, super::ReadFilter<ListSlot>>,
    mut commands: Commands,
) {
    for (entity, context, settings, mut retention, mut sequence) in &mut requests {
        if retention.page > 0 {
            let Some(output) = LatestRead::from((&results, entity)).0 else {
                continue;
            };
            let value: serde_json::Value = match CapturedText::try_from(output)
                .and_then(|text| serde_json::from_str(text.0).map_err(|error| error.to_string()))
            {
                Ok(value) => value,
                Err(error) => {
                    commands.entity(entity).insert(Completed::from(error));
                    continue;
                }
            };
            let Some(total) = value["total_count"].as_u64() else {
                commands
                    .entity(entity)
                    .insert(Completed::from("Incomplete cache inventory"));
                continue;
            };
            let rows: Vec<Entry> = match serde_json::from_value(value["actions_caches"].clone()) {
                Ok(value) => value,
                Err(error) => {
                    commands
                        .entity(entity)
                        .insert(Completed::from(error.to_string()));
                    continue;
                }
            };
            if total > 2000 || retention.total.is_some_and(|previous| previous != total) {
                commands.entity(entity).insert(Completed::from(
                    "Cache inventory changed or exceeds bound; caches retained",
                ));
                continue;
            }
            retention.total = Some(total);
            let existing: Vec<_> = entries
                .iter()
                .filter(|(owner, _)| owner.0 == entity)
                .map(|(_, entry)| entry.id)
                .collect();
            let mut seen = BTreeSet::new();
            if rows.iter().any(|row| {
                row.id == 0
                    || existing.contains(&row.id)
                    || !seen.insert(row.id)
                    || retention
                        .closed_pr
                        .is_some_and(|number| row.reference != format!("refs/pull/{number}/merge"))
            }) {
                commands.entity(entity).insert(Completed::from(
                    "Cache inventory identity differs; caches retained",
                ));
                continue;
            }
            let count = existing.len() as u64 + rows.len() as u64;
            if count > total || rows.is_empty() && count < total {
                commands
                    .entity(entity)
                    .insert(Completed::from("Incomplete cache page; caches retained"));
                continue;
            }
            for row in rows {
                commands.spawn((row, EntryOwner(entity), ChildOf(entity)));
            }
            if count == total {
                commands.entity(entity).insert(Listed);
                continue;
            }
        }
        retention.page += 1;
        let mut endpoint = format!(
            "repos/{}/actions/caches?per_page=100&page={}&sort=created_at&direction=asc",
            retention.repository, retention.page
        );
        if let Some(number) = retention.closed_pr {
            endpoint.push_str(&format!("&ref=refs%2Fpull%2F{number}%2Fmerge"));
        } else {
            endpoint.push_str("&key=vmux-source-v4-");
        }
        commands.spawn(IoRequest::from((
            entity,
            &mut *sequence,
            Capture::from((&context.root, &settings.0, "gh", &["api", &endpoint])),
            ListSlot,
        )));
    }
}

fn plan(
    mut requests: Query<
        '_,
        '_,
        (Entity, &'static Retention, &'static mut Sequence),
        (ActiveRoot, With<Listed>, Without<Planned>),
    >,
    entries: Query<'_, '_, (Entity, &'static EntryOwner, &'static Entry)>,
    mut commands: Commands,
) {
    for (entity, retention, mut sequence) in &mut requests {
        let mut groups: BTreeMap<(String, String), Vec<(Entity, &Entry)>> = BTreeMap::new();
        let mut selected = Vec::new();
        for (id, owner, entry) in &entries {
            if owner.0 != entity {
                continue;
            }
            if retention.closed_pr.is_some() {
                selected.push((id, entry));
                continue;
            }
            if entry.reference != "refs/heads/main" && !entry.reference.starts_with("refs/pull/") {
                continue;
            }
            if let Some(group) = CacheGroup::from(entry).0 {
                groups
                    .entry((entry.reference.clone(), group))
                    .or_default()
                    .push((id, entry));
            }
        }
        for (_, mut group) in groups {
            group.sort_by(|(_, left), (_, right)| {
                right
                    .created_at
                    .cmp(&left.created_at)
                    .then(right.id.cmp(&left.id))
            });
            selected.extend(group.into_iter().skip(1));
        }
        let mut report = Vec::new();
        for (id, entry) in selected {
            commands.entity(id).insert(Prunable);
            report.push(serde_json::json!({"id": entry.id, "key": entry.key, "ref": entry.reference, "bytes": entry.size_in_bytes, "last_accessed_at": entry.last_accessed_at}));
        }
        let output =
            serde_json::json!({"apply": retention.apply, "delete": report}).to_string() + "\n";
        commands.spawn(IoEmit::from((
            entity,
            &mut *sequence,
            Print(output.into_bytes()),
            PrintSlot,
        )));
        commands.entity(entity).insert(Planned);
    }
}

fn delete(
    mut requests: Query<
        '_,
        '_,
        (
            Entity,
            &'static Context,
            &'static Settings,
            &'static mut Retention,
            &'static mut Sequence,
        ),
        (ActiveRoot, With<Planned>),
    >,
    candidates: Query<
        '_,
        '_,
        (Entity, &'static EntryOwner, &'static Entry),
        (With<Prunable>, Without<Deleted>),
    >,
    results: Query<super::ReadRow<Captured>, super::ReadFilter<DeleteSlot>>,
    mut commands: Commands,
) {
    for (entity, context, settings, mut retention, mut sequence) in &mut requests {
        if !retention.apply {
            continue;
        }
        if let Some(current) = retention.current {
            let Some(output) = LatestRead::from((&results, entity)).0 else {
                continue;
            };
            if let Err(error) = CapturedText::try_from(output) {
                commands.entity(entity).insert(Completed::from(error));
                continue;
            }
            commands.entity(current).insert(Deleted);
            retention.current = None;
            continue;
        }
        let Some((id, _, entry)) = candidates
            .iter()
            .filter(|(_, owner, _)| owner.0 == entity)
            .min_by_key(|(_, _, entry)| entry.id)
        else {
            continue;
        };
        commands.spawn(IoRequest::from((
            entity,
            &mut *sequence,
            Capture::from((
                &context.root,
                &settings.0,
                "gh",
                &[
                    "api",
                    "--method",
                    "DELETE",
                    &format!("repos/{}/actions/caches/{}", retention.repository, entry.id),
                ],
            )),
            DeleteSlot,
        )));
        retention.current = Some(id);
    }
}

fn finish(
    requests: Query<'_, '_, (Entity, &'static Retention), (ActiveRoot, With<Planned>)>,
    candidates: Query<
        '_,
        '_,
        (Entity, &'static EntryOwner, &'static Entry),
        (With<Prunable>, Without<Deleted>),
    >,
    prints: Query<super::ReadRow<Written>, super::ReadFilter<PrintSlot>>,
    mut commands: Commands,
) {
    for (entity, retention) in &requests {
        if LatestRead::from((&prints, entity)).0.is_none() || retention.current.is_some() {
            continue;
        }
        if retention.apply && candidates.iter().any(|(_, owner, _)| owner.0 == entity) {
            continue;
        }
        commands.entity(entity).insert(Completed(Ok(0)));
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use serde_json::json;

    use crate::ci::runtime::tests::Fixture;

    #[test]
    fn retention_preserves_latest_generation_per_ref_and_unknown_cache_types() {
        let mut fixture = Fixture::new();
        fixture
            .environment
            .values
            .insert(("VMUX_CACHE_CLOSED_PR").into(), ("").into());
        let prefix = format!(
            "vmux-source-v4-Linux-X64-test-{}-{}",
            "c".repeat(64),
            "d".repeat(64)
        );
        let mut rows = Vec::new();
        for (id, reference, created) in [
            (1, "refs/heads/main", "2026-01-01T00:00:00Z"),
            (2, "refs/heads/main", "2026-01-02T00:00:00Z"),
            (3, "refs/pull/5/merge", "2026-01-01T00:00:00Z"),
            (4, "refs/pull/5/merge", "2026-01-02T00:00:00Z"),
            (5, "refs/pull/5/merge", "2026-01-03T00:00:00Z"),
        ] {
            rows.push(json!({"id": id, "key": format!("{prefix}-{id:040x}"), "ref": reference, "created_at": created, "last_accessed_at": created, "size_in_bytes": 100}));
        }
        rows.push(json!({"id": 6, "key": "sccache-content-key", "ref": "refs/heads/main", "created_at": "2026-01-01T00:00:00Z", "last_accessed_at": "2026-01-01T00:00:00Z", "size_in_bytes": 10}));
        rows.push(json!({"id": 7, "key": format!("{prefix}-{}", "e".repeat(40)), "ref": "refs/heads/feature", "created_at": "2026-01-01T00:00:00Z", "last_accessed_at": "2026-01-01T00:00:00Z", "size_in_bytes": 10}));
        fixture.json(
            "caches.json",
            &json!({"total_count": rows.len(), "actions_caches": rows}),
        );
        fixture.mock_gh("#!/bin/sh\ncase \"$*\" in\n*DELETE*) echo \"$*\" >> deleted ;;\n*) cat caches.json ;;\nesac\n");
        let output = fixture.run("cache-prune", &[]).unwrap();
        let report: serde_json::Value = serde_json::from_str(&output).unwrap();
        let ids: Vec<_> = report["delete"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| row["id"].as_u64().unwrap())
            .collect();
        assert_eq!(ids.len(), 3);
        assert!(ids.contains(&1));
        assert!(ids.contains(&3));
        assert!(ids.contains(&4));
        assert!(!fixture.root().join("deleted").exists());
        fixture.run("cache-prune", &["--apply"]).unwrap();
        let deleted = fs::read_to_string(fixture.root().join("deleted")).unwrap();
        assert_eq!(
            deleted.lines().collect::<Vec<_>>(),
            [
                "api --method DELETE repos/fixture/repository/actions/caches/1",
                "api --method DELETE repos/fixture/repository/actions/caches/3",
                "api --method DELETE repos/fixture/repository/actions/caches/4"
            ]
        );
    }

    #[test]
    fn closed_pr_cleanup_refuses_open_prs_foreign_branches_and_incomplete_pages() {
        let mut fixture = Fixture::new();
        fixture
            .environment
            .values
            .insert(("VMUX_CACHE_CLOSED_PR").into(), ("5").into());
        fixture.json("pull.json", &json!({"number": 5, "state": "open"}));
        fixture.json(
            "caches.json",
            &json!({"total_count": 0, "actions_caches": []}),
        );
        fixture.mock_gh("#!/bin/sh\ncase \"$*\" in\n*DELETE*) echo deleted >> deleted ;;\n*pulls*) cat pull.json ;;\n*) cat caches.json ;;\nesac\n");
        assert!(
            fixture
                .run("cache-prune", &["--apply"])
                .unwrap_err()
                .contains("not closed")
        );
        assert!(!fixture.root().join("deleted").exists());
        fixture.json("pull.json", &json!({"number": 5, "state": "closed"}));
        fixture.run("cache-prune", &["--apply"]).unwrap();
        fixture.json("caches.json", &json!({"total_count": 1, "actions_caches": [{"id": 1, "key": "cache", "ref": "refs/pull/6/merge", "created_at": "2026-01-01T00:00:00Z", "last_accessed_at": "2026-01-01T00:00:00Z", "size_in_bytes": 1}]}));
        assert!(
            fixture
                .run("cache-prune", &["--apply"])
                .unwrap_err()
                .contains("identity")
        );
        assert!(!fixture.root().join("deleted").exists());
        fixture.json(
            "caches.json",
            &json!({"total_count": 1, "actions_caches": []}),
        );
        assert!(
            fixture
                .run("cache-prune", &["--apply"])
                .unwrap_err()
                .contains("Incomplete")
        );
        assert!(!fixture.root().join("deleted").exists());
    }

    #[test]
    fn paginated_retention_waits_for_the_complete_inventory_before_deleting() {
        let mut fixture = Fixture::new();
        fixture
            .environment
            .values
            .insert(("VMUX_CACHE_CLOSED_PR").into(), ("").into());
        let prefix = format!(
            "vmux-source-v4-Linux-X64-test-{}-{}",
            "c".repeat(64),
            "d".repeat(64)
        );
        let mut rows = Vec::new();
        for id in 1..=3 {
            rows.push(json!({"id": id, "key": format!("{prefix}-{id:040x}"), "ref": "refs/heads/main", "created_at": format!("2026-01-0{id}T00:00:00Z"), "last_accessed_at": "2026-01-01T00:00:00Z", "size_in_bytes": 100}));
        }
        fixture.json(
            "first.json",
            &json!({"total_count": 3, "actions_caches": &rows[..2]}),
        );
        fixture.json(
            "second.json",
            &json!({"total_count": 3, "actions_caches": &rows[2..]}),
        );
        fixture.mock_gh(
            r#"#!/bin/sh
case "$*" in
    *DELETE*) test -f complete || exit 1; echo "$*" >> deleted; exit 0 ;;
esac
query=${2#*\?}
cache_page=
cache_sort=
cache_direction=
IFS='&'
for parameter in $query; do
    case "$parameter" in
        page=*) cache_page=${parameter#page=} ;;
        sort=*) cache_sort=${parameter#sort=} ;;
        direction=*) cache_direction=${parameter#direction=} ;;
    esac
done
test "$cache_sort" = created_at || exit 1
test "$cache_direction" = asc || exit 1
case "$cache_page" in
    1) cat first.json ;;
    2) touch complete; cat second.json ;;
    *) exit 1 ;;
esac
"#,
        );
        fixture.run("cache-prune", &["--apply"]).unwrap();
        assert_eq!(
            fs::read_to_string(fixture.root().join("deleted")).unwrap(),
            "api --method DELETE repos/fixture/repository/actions/caches/1\napi --method DELETE repos/fixture/repository/actions/caches/2\n"
        );
        fs::remove_file(fixture.root().join("deleted")).unwrap();
        for response in [
            json!({"total_count": 4, "actions_caches": &rows[2..]}),
            json!({"total_count": 3, "actions_caches": &rows[..1]}),
            json!({"total_count": 3, "actions_caches": []}),
        ] {
            fixture.json("second.json", &response);
            assert!(fixture.run("cache-prune", &["--apply"]).is_err());
            assert!(!fixture.root().join("deleted").exists());
        }
    }

    #[test]
    fn closed_pr_cleanup_deletes_only_verified_cache_ids_and_reports_delete_failures() {
        let mut fixture = Fixture::new();
        fixture
            .environment
            .values
            .insert(("VMUX_CACHE_CLOSED_PR").into(), ("5").into());
        fixture.json("pull.json", &json!({"number": 5, "state": "closed"}));
        let row = json!({"id": 1, "key": "opaque-cache-key", "ref": "refs/pull/5/merge", "created_at": "2026-01-01T00:00:00Z", "last_accessed_at": "2026-01-01T00:00:00Z", "size_in_bytes": 1});
        fixture.mock_gh("#!/bin/sh\ncase \"$*\" in\n*DELETE*) echo \"$*\" >> deleted; test ! -f refuse ;;\n*pulls/5*) cat pull.json ;;\n*ref=refs%2Fpull%2F5%2Fmerge*) cat caches.json ;;\n*) exit 1 ;;\nesac\n");
        for response in [
            json!({"total_count": 2, "actions_caches": [&row, &row]}),
            json!({"total_count": 2001, "actions_caches": [&row]}),
        ] {
            fixture.json("caches.json", &response);
            assert!(fixture.run("cache-prune", &["--apply"]).is_err());
            assert!(!fixture.root().join("deleted").exists());
        }
        fixture.json(
            "caches.json",
            &json!({"total_count": 1, "actions_caches": [&row]}),
        );
        fixture.run("cache-prune", &["--apply"]).unwrap();
        assert_eq!(
            fs::read_to_string(fixture.root().join("deleted")).unwrap(),
            "api --method DELETE repos/fixture/repository/actions/caches/1\n"
        );
        fixture.write("refuse", "");
        assert!(fixture.run("cache-prune", &["--apply"]).is_err());
    }

    #[test]
    fn unrelated_compiler_objects_do_not_consume_the_source_inventory_bound() {
        let mut fixture = Fixture::new();
        fixture
            .environment
            .values
            .insert(("VMUX_CACHE_CLOSED_PR").into(), ("").into());
        let prefix = format!(
            "vmux-source-v4-Linux-X64-test-{}-{}",
            "c".repeat(64),
            "d".repeat(64)
        );
        let mut rows = Vec::new();
        for id in 1..=2 {
            rows.push(json!({"id": id, "key": format!("{prefix}-{id:040x}"), "ref": "refs/heads/main", "created_at": format!("2026-01-0{id}T00:00:00Z"), "last_accessed_at": "2026-01-01T00:00:00Z", "size_in_bytes": 100}));
        }
        fixture.json(
            "sources.json",
            &json!({"total_count": 2, "actions_caches": rows}),
        );
        fixture.json(
            "all.json",
            &json!({"total_count": 2001, "actions_caches": []}),
        );
        fixture.mock_gh(
            r#"#!/bin/sh
case "$*" in
    *DELETE*) echo "$*" >> deleted ;;
    *)
        case "&${2#*\?}&" in
            *'&key=vmux-source-v4-&'*) cat sources.json ;;
            *) cat all.json ;;
        esac ;;
esac
"#,
        );
        fixture.run("cache-prune", &["--apply"]).unwrap();
        assert_eq!(
            fs::read_to_string(fixture.root().join("deleted")).unwrap(),
            "api --method DELETE repos/fixture/repository/actions/caches/1\n"
        );
    }
}
