use super::*;
use bevy_tasks::TaskPoolBuilder;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::time::{Duration, Instant};

struct Fixture {
    app: App,
    directory: PathBuf,
}

#[cfg(test)]
impl Fixture {
    fn new(booted: &str, available: &str, block_boot: bool, boot_exit: u8) -> Self {
        IoTaskPool::get_or_init(|| TaskPoolBuilder::new().num_threads(4).build());
        let directory = std::env::temp_dir().join(format!(
            "vmx253-simulator-attachment-{}",
            uuid::Uuid::new_v4()
        ));
        fs::create_dir(&directory).unwrap();
        fs::write(directory.join("actions"), "").unwrap();
        fs::write(directory.join("booted.json"), booted).unwrap();
        fs::write(directory.join("available.json"), available).unwrap();
        fs::write(directory.join("boot-exit"), boot_exit.to_string()).unwrap();
        if block_boot {
            fs::write(directory.join("block-boot"), "").unwrap();
        }
        let axe = directory.join("axe");
        fs::write(
            &axe,
            r#"#!/bin/sh
fixture_dir=$(dirname "$0")
printf '%s\n' "$*" >> "$fixture_dir/actions"
if [ "$1" = "--version" ]; then
    printf 'fixture axe\n'
    exit 0
fi
while [ -d "$fixture_dir" ] && [ ! -f "$fixture_dir/release-axe" ]; do
    sleep 0.01
done
exit 1
"#,
        )
        .unwrap();
        fs::set_permissions(&axe, fs::Permissions::from_mode(0o700)).unwrap();
        let xcrun = directory.join("xcrun");
        fs::write(&xcrun, r#"#!/bin/sh
fixture_dir=$(dirname "$0")
printf '%s\n' "$*" >> "$fixture_dir/actions"
if [ "$2" = "list" ]; then
    cat "$fixture_dir/$4.json"
    exit 0
fi
if [ "$2" = "boot" ]; then
    while [ -d "$fixture_dir" ] && [ -f "$fixture_dir/block-boot" ] && [ ! -f "$fixture_dir/release-boot" ]; do
        sleep 0.01
    done
    if [ -f "$fixture_dir/boot-exit" ]; then
        exit "$(cat "$fixture_dir/boot-exit")"
    fi
    exit 1
fi
if [ "$2" = "bootstatus" ]; then
    exit 0
fi
exit 1
"#).unwrap();
        fs::set_permissions(&xcrun, fs::Permissions::from_mode(0o700)).unwrap();
        let mut app = App::new();
        app.insert_resource(NativePaths {
            executable: None,
            xcrun,
            axe: Some(axe),
        })
        .add_plugins((vmux_ecs::OperationPlugin, AttachmentPlugin));
        Self { app, directory }
    }

    fn page(&mut self, url: &str) -> Entity {
        self.app
            .world_mut()
            .spawn((
                PageReady,
                PageMetadata {
                    url: url.to_owned(),
                    ..Default::default()
                },
            ))
            .id()
    }

    fn wait(&mut self, mut ready: impl FnMut(&World) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            self.app.update();
            if ready(self.app.world()) {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "attachment did not reach the expected observable state"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn actions(&self) -> Vec<String> {
        fs::read_to_string(self.directory.join("actions"))
            .unwrap()
            .lines()
            .map(str::to_owned)
            .collect()
    }

    fn wait_action(&mut self, action: &str) {
        let path = self.directory.join("actions");
        self.wait(|_| {
            fs::read_to_string(&path)
                .unwrap()
                .lines()
                .any(|line| line == action)
        });
    }

    fn operation(&self, page: Entity) -> Entity {
        vmux_ecs::EntityTargetOps(*self.app.world().get::<EntityTarget<Attempt>>(page).unwrap())
            .entity()
    }

    fn selected(&mut self, page: Entity) -> SimulatorDevice {
        self.wait(|world| {
            world
                .get::<EntityTarget<Attempt>>(page)
                .is_some_and(|target| {
                    world
                        .get::<AttemptDevice>(vmux_ecs::EntityTargetOps(*target).entity())
                        .is_some()
                })
        });
        SimulatorDevice::from(
            self.app
                .world()
                .get::<AttemptDevice>(self.operation(page))
                .unwrap(),
        )
    }

    fn concurrent_pixels(&mut self) -> [Option<(u32, u32)>; 2] {
        for (name, width, height) in [("first", 7u32, 13u32), ("second", 19u32, 23u32)] {
            let mut png = vec![0; 24];
            png[..8].copy_from_slice(b"\x89PNG\r\n\x1a\n");
            png[12..16].copy_from_slice(b"IHDR");
            png[16..20].copy_from_slice(&width.to_be_bytes());
            png[20..24].copy_from_slice(&height.to_be_bytes());
            fs::write(self.directory.join(format!("{name}.png")), png).unwrap();
        }
        let path = self.directory.join("pixel-axe");
        let tmp = self.directory.join("pixel-axe.tmp");
        fs::write(
            &tmp,
            r#"#!/bin/sh
set -eu
fixture_dir=$(dirname "$0")
exec 2>>"$fixture_dir/pixel-stderr"
output=$5
printf '%s\n' "$output" >> "$fixture_dir/pixel-outputs"
if (set -C; : > "$fixture_dir/first") 2>/dev/null; then
    cat "$fixture_dir/first.png" > "$output"
    : > "$fixture_dir/first-ready"
else
    cat "$fixture_dir/second.png" > "$output"
    : > "$fixture_dir/second-ready"
fi
attempt=0
while [ ! -f "$fixture_dir/release-pixels" ]; do
    attempt=$((attempt + 1))
    if [ "$attempt" -ge 2000 ]; then exit 1; fi
    sleep 0.01
done
"#,
        )
        .unwrap();
        fs::set_permissions(&tmp, fs::Permissions::from_mode(0o700)).unwrap();
        fs::rename(&tmp, &path).unwrap();
        let mut app = App::new();
        app.add_plugins((
            vmux_ecs::OperationPlugin,
            vmux_ecs::TokioRuntimePlugin::default(),
            session::AttachmentSessionPlugin,
        ))
        .add_systems(
            Update,
            poll::<Pixels>
                .before(SessionSet)
                .run_if(any_with_component::<NativeTask<Pixels>>),
        );
        let first = app
            .world_mut()
            .spawn((
                Operation::bundle("simulator.attach").unwrap().running(),
                Attempt,
                Phase::Pixels,
                AttemptAxe { path: path.clone() },
                AttemptDevice {
                    udid: "SHARED".into(),
                    name: "Phone".into(),
                    version: None,
                },
            ))
            .id();
        let second = app
            .world_mut()
            .spawn((
                Operation::bundle("simulator.attach").unwrap().running(),
                Attempt,
                Phase::Pixels,
                AttemptAxe { path },
                AttemptDevice {
                    udid: "SHARED".into(),
                    name: "Phone".into(),
                    version: None,
                },
            ))
            .id();
        app.update();
        let deadline = Instant::now() + Duration::from_secs(15);
        let mut ready = false;
        while Instant::now() < deadline {
            if self.directory.join("first-ready").is_file()
                && self.directory.join("second-ready").is_file()
            {
                ready = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        fs::write(self.directory.join("release-pixels"), "").unwrap();
        let poll_deadline = Instant::now() + Duration::from_secs(15);
        while app.world().get::<Pixels>(first).is_none()
            || app.world().get::<Pixels>(second).is_none()
        {
            assert!(
                Instant::now() < poll_deadline,
                "pixel reads did not complete"
            );
            app.update();
            std::thread::sleep(Duration::from_millis(5));
        }
        let results = [
            app.world().get::<Pixels>(first).unwrap().0,
            app.world().get::<Pixels>(second).unwrap().0,
        ];
        assert!(
            ready,
            "both native snapshot commands must overlap (first_ready={}, second_ready={}, results={results:?}, outputs={:?}, stderr={:?})",
            self.directory.join("first-ready").is_file(),
            self.directory.join("second-ready").is_file(),
            fs::read_to_string(self.directory.join("pixel-outputs")),
            fs::read_to_string(self.directory.join("pixel-stderr")),
        );
        results
    }

    fn release_boot(&self) {
        fs::write(self.directory.join("release-boot"), "").unwrap();
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let world = self.app.world_mut();
        let operations: Vec<Entity> = world
            .query_filtered::<Entity, With<Attempt>>()
            .iter(world)
            .collect();
        let pages: Vec<Entity> = world
            .query_filtered::<Entity, With<PageReady>>()
            .iter(world)
            .collect();
        for page in pages {
            world.despawn(page);
        }
        for entity in &operations {
            world.entity_mut(*entity).insert(OperationState::Canceled);
        }
        let _ = fs::write(self.directory.join("release-boot"), "");
        let _ = fs::write(self.directory.join("release-axe"), "");
        self.wait(|world| {
            operations
                .iter()
                .all(|entity| world.get::<Attempt>(*entity).is_none())
        });
        fs::remove_dir_all(&self.directory).unwrap();
    }
}

#[test]
fn canonical_device_selection_uses_the_newest_available_runtime_and_stable_order() {
    let booted = r#"{"devices":{
        "com.apple.CoreSimulator.SimRuntime.watchOS-27-0":[{"udid":"WATCH","name":"Watch"}],
        "com.apple.CoreSimulator.SimRuntime.iOS-9-0":[{"udid":"OLD","name":"Phone"}],
        "com.apple.CoreSimulator.SimRuntime.iOS-10-0":[
            {"udid":"UNAVAILABLE","name":"Phone","isAvailable":false},
            {"udid":"FIRST","name":"Phone"},
            {"udid":"SECOND","name":"Phone"}
        ]
    }}"#;
    let mut fixture = Fixture::new(booted, r#"{"devices":{}}"#, false, 0);
    let page = fixture.page("vmux://simulator");
    let device = fixture.selected(page);
    assert_eq!(device.udid, "FIRST");
    assert_eq!(device.version.unwrap().as_str(), "10.0");
    fixture.wait_action("describe-ui --udid FIRST");
    assert_eq!(
        fixture
            .actions()
            .iter()
            .filter(|action| action.starts_with("simctl "))
            .cloned()
            .collect::<Vec<_>>(),
        ["simctl list devices booted -j"]
    );
}

#[test]
fn pinned_routes_select_independent_devices_for_each_page() {
    let booted = r#"{"devices":{
        "com.apple.CoreSimulator.SimRuntime.iOS-9-0":[{"udid":"OLD","name":"Phone"}],
        "com.apple.CoreSimulator.SimRuntime.iOS-10-0":[
            {"udid":"REGULAR","name":"Phone"},
            {"udid":"PRO","name":"Phone Pro"}
        ]
    }}"#;
    let mut fixture = Fixture::new(booted, r#"{"devices":{}}"#, false, 0);
    let older = fixture.page("vmux://simulator/ios/9.0");
    let pro = fixture.page("vmux://simulator/ios/10.0/Phone%20Pro");
    assert_eq!(fixture.selected(older).udid, "OLD");
    assert_eq!(fixture.selected(pro).udid, "PRO");
    assert_ne!(fixture.operation(older), fixture.operation(pro));
}

#[test]
fn readiness_is_checked_after_a_boot_command_reports_failure() {
    let available = r#"{"devices":{"com.apple.CoreSimulator.SimRuntime.iOS-10-0":[{"udid":"BOOT","name":"Phone"}]}}"#;
    let mut fixture = Fixture::new(r#"{"devices":{}}"#, available, false, 1);
    let page = fixture.page("vmux://simulator/ios/10.0");
    fixture.wait_action("describe-ui --udid BOOT");
    assert_eq!(fixture.selected(page).udid, "BOOT");
    assert_eq!(
        fixture
            .actions()
            .iter()
            .filter(|action| action.starts_with("simctl "))
            .cloned()
            .collect::<Vec<_>>(),
        [
            "simctl list devices booted -j",
            "simctl list devices available -j",
            "simctl boot BOOT",
            "simctl bootstatus BOOT -b"
        ]
    );
}

#[test]
fn replacing_a_route_retains_accepted_io_until_drain_and_rejects_its_result() {
    let available = r#"{"devices":{
        "com.apple.CoreSimulator.SimRuntime.iOS-9-0":[{"udid":"OLD","name":"Phone"}],
        "com.apple.CoreSimulator.SimRuntime.iOS-10-0":[{"udid":"NEW","name":"Phone"}]
    }}"#;
    let mut fixture = Fixture::new(r#"{"devices":{}}"#, available, true, 0);
    let page = fixture.page("vmux://simulator/ios/9.0");
    fixture.wait_action("simctl boot OLD");
    let old = fixture.operation(page);
    fixture
        .app
        .world_mut()
        .get_mut::<PageMetadata>(page)
        .unwrap()
        .url = "vmux://simulator/ios/10.0".to_owned();
    for _ in 0..3 {
        fixture.app.update();
    }
    assert_eq!(fixture.operation(page), old);
    assert_eq!(
        fixture.app.world().get::<OperationState>(old),
        Some(&OperationState::Canceled)
    );
    assert!(fixture.app.world().get::<OperationRetained>(old).is_some());
    assert!(fixture.app.world().get::<Busy>(old).is_some());
    assert!(
        !fixture
            .actions()
            .iter()
            .any(|action| action == "simctl bootstatus OLD -b")
    );
    fixture.release_boot();
    fixture.wait(|world| {
        world
            .get::<EntityTarget<Attempt>>(page)
            .is_some_and(|target| vmux_ecs::EntityTargetOps(*target).entity() != old)
    });
    assert!(fixture.app.world().get::<Attempt>(old).is_none());
    assert!(fixture.app.world().get::<OperationRetained>(old).is_none());
    assert_eq!(fixture.selected(page).udid, "NEW");
    fixture.wait_action("describe-ui --udid NEW");
    assert!(
        !fixture
            .actions()
            .iter()
            .any(|action| action == "simctl bootstatus OLD -b")
    );
}

#[test]
fn concurrent_pixel_reads_preserve_each_snapshot_and_release_owned_files() {
    let mut fixture = Fixture::new(r#"{"devices":{}}"#, r#"{"devices":{}}"#, false, 0);
    let mut results = fixture.concurrent_pixels();
    results.sort();
    assert_eq!(results, [Some((7, 13)), Some((19, 23))]);
    let outputs = fs::read_to_string(fixture.directory.join("pixel-outputs")).unwrap();
    for path in outputs.lines() {
        assert!(
            !PathBuf::from(path).exists(),
            "snapshot file was retained after IO completed"
        );
    }
}

#[test]
fn booting_attempts_do_not_expose_simulator_device_or_axe_before_finish() {
    let available = r#"{"devices":{"com.apple.CoreSimulator.SimRuntime.iOS-10-0":[{"udid":"BOOT","name":"Phone"}]}}"#;
    let mut fixture = Fixture::new(r#"{"devices":{}}"#, available, true, 0);
    let page = fixture.page("vmux://simulator/ios/10.0");
    fixture.wait_action("simctl boot BOOT");
    let operation = fixture.operation(page);
    let world = fixture.app.world_mut();
    assert!(world.get::<AttemptDevice>(operation).is_some());
    assert!(world.get::<AttemptAxe>(operation).is_some());
    assert_eq!(world.query::<&SimulatorDevice>().iter(world).count(), 0);
    assert_eq!(world.query::<&Axe>().iter(world).count(), 0);
}
