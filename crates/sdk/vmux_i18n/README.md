# `vmux_i18n`

Fluent localization, locale resolution, and embedded catalog runtime for Vmux Framework.

Part of the [Vmux Framework](https://vmux.ai/docs/framework) (`MIT OR Apache-2.0`). Extracted from `vmux_ui` so host, daemon, CLI, WebAssembly, and non-UI crates can localize strings with zero Dioxus UI dependencies.

## Quickstart

```rust
use vmux_i18n::{Locale, TranslationValue, translate, translate_with};

fn main() {
    let locale = Locale::requested(Some("en-US"));
    locale.make_current();
    locale
        .register_catalog("greeting = Hello, { $name }!\n")
        .expect("valid Fluent catalog");

    let text = translate_with("greeting", &[("name", TranslationValue::String("Vmux"))]);
    let fallback = translate("missing-key");
    let _ = (locale.as_str(), locale.direction(), text, fallback);
}
```

## Cargo Features

| Feature | Default | Description |
| --- | --- | --- |
| `product` | No | Opts in to product-tier catalog configuration |

All bundled Fluent catalogs (`locales/*.ftl`) are embedded by default and can be extended or overridden at runtime via `Locale::register_catalog` and `Locale::load_overrides`.

## Core API Surface

- **Free functions**: `translate`, `translate_with`, `translate_humanized`.
- **Locale runtime**: `DEFAULT_LOCALE`, `Locale` (`preferred`, `requested`, `current`, `available`, `make_current`, `as_str`, `direction`, `name`, `translate`, `translate_with`, `translate_humanized`, `load_overrides`, `register_catalog`).
- **Arguments & errors**: `TranslationValue::{String, Number}`, `CatalogError::{InvalidFluentSource, ResourceConflict}`.

## Documentation

- [Framework overview](https://vmux.ai/docs/framework) ([source](https://github.com/vmux-ai/vmux/blob/main/docs/dx/framework.md))
- [Crates, features, and macros reference](https://vmux.ai/docs/framework-reference) ([source](https://github.com/vmux-ai/vmux/blob/main/docs/dx/framework/framework-reference.md))

## License

Dual-licensed under `MIT OR Apache-2.0`.
