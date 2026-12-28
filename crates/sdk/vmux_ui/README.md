# `vmux_ui`

Headless Bevy ECS widget/navigation state machines and Dioxus UI component kit, theme tokens, Fluent i18n, and state hooks for Vmux Framework.

Part of the [Vmux Framework](https://vmux.ai/docs/framework) pure-Rust Bevy ECS + Dioxus application SDK.
For most external applications, depend on the [`vmux_sdk`](https://crates.io/crates/vmux_sdk) facade crate and enable the corresponding feature flag (`widgets`, `nav`, or `ui`).

## Cargo features

- `default-features = false`: pure Bevy ECS headless widget (`vmux_ui::widgets`) and navigation (`vmux_ui::nav`) state machines with zero Dioxus dependencies.
- `dioxus` (default): Dioxus UI component kit, theme tokens, Fluent i18n, and state hooks.
- `tui-theme`: terminal theme palettes, colors, and ANSI/frame formatting helpers (`vmux_ui::tui::theme`) with zero Dioxus dependencies.
- `tui`: declarative Dioxus text-grid renderer and ECS terminal surface host (`vmux_ui::tui`).
- `product`: product-specific extensions on top of `dioxus`.

## Documentation

- [Framework overview](https://vmux.ai/docs/framework) ([source](https://github.com/vmux-ai/vmux/blob/main/docs/dx/framework.md))
- [Crates, features, and macros reference](https://vmux.ai/docs/framework-reference) ([source](https://github.com/vmux-ai/vmux/blob/main/docs/dx/framework/framework-reference.md))

## License

Dual-licensed under `MIT OR Apache-2.0`.
