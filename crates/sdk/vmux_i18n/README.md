# `vmux_i18n`

Fluent localization, locale resolution, and catalog runtime for Vmux Framework.

Part of the [Vmux Framework](https://vmux.ai/docs/framework) pure-Rust Bevy ECS + Dioxus application SDK.
Extracted from `vmux_ui` so host, service, CLI, and non-UI crates can localize strings without pulling in Dioxus UI dependencies.

## Cargo features

- `product`: embeds the 15 bundled Vmux product Fluent catalogs (`locales/*.ftl`) and enables `Locale::slash_commands`.

## License

Dual-licensed under `MIT OR Apache-2.0`.
