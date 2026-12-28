# `vmux_query`

Headless pure Data-Oriented Bevy ECS query cache with stale-while-revalidate, tag invalidation, infinite cursor pagination, and mutations.

Part of [`vmux_sdk`](https://crates.io/crates/vmux_sdk) (`MIT OR Apache-2.0`). Fetch lifecycles, exponential retry backoff, and garbage collection run in Bevy ECS on top of `vmux_job` and `vmux_time`, keeping UI clients strictly declarative.

## Quickstart

```rust
use bevy_app::{App, Startup, Update};
use bevy_ecs::prelude::Commands;
use vmux_query::{QueryClient, QueryPlugin, QuerySubscription};

struct CrateInfo;

fn main() {
    let mut app = App::new();
    app.add_plugins(
        QueryPlugin::for_query(CrateInfo, |name: String| {
            Ok::<_, String>(format!("{name}: ready"))
        })
        .with_tags(|name| vec!["crates".into(), format!("crate:{name}")]),
    )
    .add_systems(Startup, subscribe)
    .add_systems(Update, read_snapshot);
    app.update();
}

fn subscribe(mut commands: Commands) {
    commands.spawn(QuerySubscription::<CrateInfo, _>::from(
        "vmux_query".to_string(),
    ));
}

fn read_snapshot(client: QueryClient<CrateInfo, String, String>) {
    if let Some((phase, snapshot)) = client.snapshot(&"vmux_query".to_string()) {
        let _ = (phase, &snapshot.data, snapshot.revision);
    }
}
```

## Cargo Features

| Feature | Default | Description |
| --- | --- | --- |
| *(none)* | — | Ships with standard queries, infinite pagination, cache helpers, and mutations enabled by default |

When consuming through [`vmux_sdk`](https://crates.io/crates/vmux_sdk), enable the `query` feature flag (`vmux_sdk::query`).

## Core ECS Surface

- **Plugins**: `QueryRuntimePlugin`, `QueryPlugin<Q, K, V, E>`, `InfiniteQueryPlugin`, `MutationPlugin`, `QueryCachePlugin`.
- **System sets**: `QuerySet`.
- **Components**: `QueryKey`, `QuerySnapshot`, `QueryPhase`, `QueryPolicy`, `QueryTags`, `QuerySubscription`, `QuerySubscriptionManaged`, `QueryInFlight`, `QueryRetryAt`, `QueryGcDeadline`, `InfiniteQuerySubscription`, `InfinitePages`, `MutationRecord`, `MutationPhase`.
- **Messages**: `QueryFetchRequest`, `QueryCancelRequest`, `QueryInvalidate`, `QueryInvalidateTag`, `FetchNextPage`, `FetchPreviousPage`, `InfiniteFetchRequest`, `InfiniteCancelRequest`, `InfiniteInvalidate`, `MutationRequest`, `MutationCompleted`, `MutationFailed`.
- **SystemParams**: `QueryClient`, `InfiniteQueryClient`, `QueryCacheClient`.

## Documentation

- [Framework overview](https://vmux.ai/docs/framework) ([source](https://github.com/vmux-ai/vmux/blob/main/docs/dx/framework.md))
- [Crates, features, and macros reference](https://vmux.ai/docs/framework-reference) ([source](https://github.com/vmux-ai/vmux/blob/main/docs/dx/framework/framework-reference.md))

## License

Dual-licensed under `MIT OR Apache-2.0`.
