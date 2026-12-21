# `vmux_i18n`

Fluent localization, locale resolution, and catalog runtime for Vmux Framework.

Part of the [Vmux Framework](https://vmux.ai/docs/framework) pure-Rust Bevy ECS + Dioxus application SDK.
Extracted from `vmux_ui` so host, service, CLI, and non-UI crates can localize strings without pulling in Dioxus UI dependencies.

## Bundled catalogs

All 15 bundled Fluent catalogs (`locales/*.ftl`) are embedded by default and can be extended or overridden at runtime via `Locale::register_catalog` and `Locale::load_overrides`.

## License

Dual-licensed under `MIT OR Apache-2.0`.
