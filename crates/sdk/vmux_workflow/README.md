# `vmux_workflow`

Headless YAML workflow DAG planner, parallel stage runner, optional Bevy ECS plugin (`host`), and optional Dioxus UI views (`ui`).

## Features

- `default = []`: Pure headless YAML workflow discovery (`.vmux/workflows` and `.github/workflows`), topological DAG staging, cycle detection, and bounded process-group step execution. Zero UI or Bevy dependencies.
- `host`: Headless Bevy ECS `WorkflowPlugin`, `Session`, `Snapshot`, and typed `EntityEvent` requests (`RefreshRequest`, `SelectRequest`, `SelectJobRequest`, `RunRequest`, `CancelRequest`).
- `ui`: Reusable Dioxus `ui::Board` component built on `vmux_ui`.

## License

Dual-licensed under MIT OR Apache-2.0.
