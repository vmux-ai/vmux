use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::{CreatedAt, LastVisitedAt, UnixMillis, Url, Visit, VisitedUrl};

pub struct HistoryPrunePlugin;

impl HistoryPrunePlugin {
    pub const RETENTION_MS: i64 = 90 * 86_400_000;
    pub const INTERVAL_MS: i64 = 3_600_000;
}

#[derive(Resource, Default)]
struct NextPruneAt(i64);

impl Plugin for HistoryPrunePlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<NextPruneAt>()
            .add_systems(Update, sweep);
    }
}

fn sweep(
    mut next_prune: ResMut<NextPruneAt>,
    commands: Commands,
    visits: Query<(Entity, &CreatedAt, &VisitedUrl), With<Visit>>,
    urls: Query<(Entity, &LastVisitedAt), With<Url>>,
) {
    let now = UnixMillis::now().0;
    if next_prune.0 == 0 {
        if visits.is_empty() && urls.is_empty() {
            return;
        }
        next_prune.0 = now.saturating_add(HistoryPrunePlugin::INTERVAL_MS);
        prune(commands, visits, urls);
        return;
    }
    if now < next_prune.0 {
        return;
    }
    next_prune.0 = now.saturating_add(HistoryPrunePlugin::INTERVAL_MS);
    prune(commands, visits, urls);
}

fn prune(
    mut commands: Commands,
    visits: Query<(Entity, &CreatedAt, &VisitedUrl), With<Visit>>,
    urls: Query<(Entity, &LastVisitedAt), With<Url>>,
) {
    let cutoff = UnixMillis::now().0 - HistoryPrunePlugin::RETENTION_MS;

    let mut pruned_visits = Vec::<Entity>::new();
    for (e, created, _) in visits.iter() {
        if created.0 < cutoff {
            commands.entity(e).despawn();
            pruned_visits.push(e);
        }
    }

    for (url_e, last) in urls.iter() {
        if last.0 < cutoff {
            let has_remaining = visits
                .iter()
                .any(|(ve, _, visited)| visited.0 == url_e && !pruned_visits.contains(&ve));
            if !has_remaining {
                commands.entity(url_e).despawn();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vmux_ecs::{PageMetadata, PrimitivesPlugin, VisitCount};

    fn app() -> App {
        let mut a = App::new();
        a.add_plugins(PrimitivesPlugin);
        a.add_systems(Update, prune);
        a
    }

    #[test]
    fn removes_old_visits_and_urls() {
        let mut a = app();
        let old = UnixMillis::now().0 - HistoryPrunePlugin::RETENTION_MS - 1000;
        let url_e = a
            .world_mut()
            .spawn((
                Url,
                PageMetadata {
                    url: "old".into(),
                    ..Default::default()
                },
                VisitCount(1),
                LastVisitedAt(old),
                CreatedAt(old),
            ))
            .id();
        a.world_mut()
            .spawn((Visit, CreatedAt(old), VisitedUrl(url_e)));
        a.update();
        assert_eq!(a.world_mut().query::<&Url>().iter(a.world()).count(), 0);
        assert_eq!(a.world_mut().query::<&Visit>().iter(a.world()).count(), 0);
    }

    #[test]
    fn keeps_recent_entries() {
        let mut a = app();
        let now = UnixMillis::now().0;
        let url_e = a
            .world_mut()
            .spawn((
                Url,
                PageMetadata {
                    url: "recent".into(),
                    ..Default::default()
                },
                VisitCount(1),
                LastVisitedAt(now),
                CreatedAt(now),
            ))
            .id();
        a.world_mut()
            .spawn((Visit, CreatedAt(now), VisitedUrl(url_e)));
        a.update();
        assert_eq!(a.world_mut().query::<&Url>().iter(a.world()).count(), 1);
        assert_eq!(a.world_mut().query::<&Visit>().iter(a.world()).count(), 1);
    }

    #[test]
    fn keeps_url_when_recent_visit_exists() {
        let mut a = app();
        let now = UnixMillis::now().0;
        let old = now - HistoryPrunePlugin::RETENTION_MS - 1000;
        let url_e = a
            .world_mut()
            .spawn((
                Url,
                PageMetadata {
                    url: "u".into(),
                    ..Default::default()
                },
                VisitCount(2),
                LastVisitedAt(now),
                CreatedAt(old),
            ))
            .id();
        a.world_mut()
            .spawn((Visit, CreatedAt(now), VisitedUrl(url_e)));
        a.update();
        assert_eq!(a.world_mut().query::<&Url>().iter(a.world()).count(), 1);
    }

    #[test]
    fn sweep_prunes_hydrated_expired_history_immediately_instead_of_deferring() {
        let mut app = App::new();
        app.add_plugins((PrimitivesPlugin, HistoryPrunePlugin));
        app.update();

        let now = UnixMillis::now().0;
        let old = now - HistoryPrunePlugin::RETENTION_MS - 1_000;
        let url_e = app
            .world_mut()
            .spawn((
                Url,
                PageMetadata {
                    url: "hydrated-old".into(),
                    ..Default::default()
                },
                VisitCount(1),
                LastVisitedAt(old),
                CreatedAt(old),
            ))
            .id();
        app.world_mut()
            .spawn((Visit, CreatedAt(old), VisitedUrl(url_e)));

        app.update();
        assert_eq!(app.world_mut().query::<&Url>().iter(app.world()).count(), 0);
        assert_eq!(
            app.world_mut().query::<&Visit>().iter(app.world()).count(),
            0
        );
    }
}
