# `vmux_dx`

Product-agnostic ECS development CLI, build orchestrator, packager, and project tooling for Vmux Framework applications.

## Overview

`vmux_dx` provides the Bevy ECS plugin (`DxPlugin`) and declarative project configuration (`DxProjectConfig`, loaded from `vmux.toml` or `[package.metadata.vmux]`) that power `vmux new`, `vmux build`, `vmux run`, `vmux serve`, `vmux bundle`, `vmux cache`, `vmux test`, `vmux lint`, `vmux doctor`, `vmux setup`, and the interactive terminal HUD.

Applications configure their own targets, stylesheet pipelines, optional packaging hooks, and workspace lint/publish policies via `vmux.toml`, `DxConfiguredProject`, and typed packaging hook observers (`BeforeBundleHook`, `VerifyBundleHook`) on their Bevy `App`.

## License

Dual-licensed under `MIT OR Apache-2.0`.
