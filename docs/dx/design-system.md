# Design System & UI DX

`crates/sdk/vmux_ui` owns the shared Dioxus component library, semantic CSS tokens, Fluent localization, and focus/IME primitives used by all Vmux desktop, mobile, web, and gallery pages.

## 1. Semantic Tokens (`crates/sdk/vmux_ui/assets/theme.css`)

Never use raw Tailwind palette colors (`amber-*`, `blue-*`, `bg-white`, `bg-black/*`) or terminal ANSI tokens (`*-ansi-*`) in product UI. Pure black/white are reserved for media frames, QR codes, and scrims; terminal ANSI tokens are reserved for `vmux_terminal` output.

### Color & Status Tokens

| Role | Utility classes | Usage |
| --- | --- | --- |
| Canvas & card | `bg-background`, `bg-card`, `bg-popover`, `text-foreground`, `text-muted-foreground` | Page surfaces, section cards, elevated popovers, primary/secondary text |
| Interactive primary | `bg-primary`, `text-primary-foreground`, `.vmux-primary-action` | Monochrome primary actions and active states |
| Status | `destructive`, `success`, `warning`, `info` (+ `-foreground`) | Errors, confirmations, warnings, informational callouts, diff tones |
| Hairline borders | `border-border`, `divide-border`, `ring-ring` | Subtle separation without heavy shadows |

### Form Control Tokens

| Token | Utility | Usage |
| --- | --- | --- |
| `--control-bg`, `--control-bg-hover`, `--control-bg-focus` | `bg-control-bg*` | Recessed control wells for `Input`, `Textarea`, `SelectField`, `Switch` |
| `--control-border`, `--control-border-hover`, `--control-border-focus` | `border-control-border*` | Tactile borders across Light, Dark, and all 6 presets |

### Surface, Typography, Elevation & Z-Index Tokens

- **Surfaces**: `--surface-subtle`, `--surface-hover`, `--surface-active`, `--surface-selected`
- **Typography**: `text-ui` (`13px`), `text-ui-sm` (`12px`), `text-ui-xs` (`11px`), `text-ui-xxs` (`10px`) — prefer semantic tokens over raw `text-[10px]` / `text-[11px]` literals.
- **Shadows**: `--shadow-popover`, `--shadow-modal`
- **Z-Index layers**: `--z-sticky` (`20`), `--z-dropdown` (`50`), `--z-panel` (`60`), `--z-modal` (`80`), `--z-popover` (`90`), `--z-tooltip` (`100`)

## 2. Form Controls & Settings Rows

Use `vmux_ui` form primitives instead of raw `<input>`, `<select>`, or `<textarea>`:

- `Input` (`InputSize::Sm` / `Md`, `invalid`, `autofocus`) and `InputGroup` (with `leading` / `trailing` addon slots)
- `Textarea` (`TextareaVariant`, `invalid`)
- `SelectField` (`SelectOptionItem`, `SelectSize::Sm` / `Md`, `id`, `aria_describedby`, always-visible chevron, localized `common-select` fallback)
- `Switch` (`SwitchSize::Sm` / `Md`, renders thumb automatically) and `Checkbox`
- `FormField` (`FieldLayout::Inline` / `Stacked`) and `SettingRow` — link `<label for>` to the control `id`, attach `aria-describedby` for description/error, render errors with `role="alert"`, and expose `modified` + `on_reset` for reset-to-default.

## 3. Overlay & Menu Selection Matrix

| Pattern | Component | Notes |
| --- | --- | --- |
| Destructive or approval confirmation | `ConfirmDialog` | Standard cancel/confirm layout, `destructive` toggle, nested focus stack |
| Single text input modal | `PromptDialog` | Uses `Input` + `use_ime_guard()` |
| Custom modal content | `DialogRoot` + `DialogContent` + `DialogTitle` + `DialogDescription` | Shared `__vmuxFocusStack` restore on close, Escape dismiss, `bg-scrim` |
| Overflow / row actions menu | `ActionMenu` + `MenuItem` + `MenuSeparator` | Hover-reveal (`subtle: true`) or persistent icon trigger |
| Right-click context menu | `ContextMenu` + `ContextMenuTrigger` + `ContextMenuContent` + `ContextMenuItem` | Auto-indexed items; omit manual `index` |
| Inline selector dropdown | `SelectField` / `DropdownSelector` + `DropdownOption` | Keyboard roving focus + `always_show_indicator` |

## 4. Core Primitives & Event Dispatch

- **Actions**: `Button` (`ButtonSize::Xs`/`Sm`/`Md`/`Lg`/`Icon`/`Block`), `IconButton` (`IconButtonSize::Xs`/`Sm`/`Md`, `active`, `subtle`, `destructive`, optional `tooltip`)
- **Data & feedback**: `Badge` (`BadgeTone`, `BadgeVariant`, `BadgeSize`, `dot`/`pulse`), `SectionCard`, `SegmentedControl` (`SegmentedControlItem::new(...).with_icon(...)`), `EmptyState`, `ErrorState`, `LoadingIcon`, `Skeleton`
- **Event dispatch**: Emit typed `#[vmux_api::ui_event]` payloads via `vmux_ui::hooks::send(&request)` (re-exported as `send_ui_event` in `vmux_sdk::prelude`).

## 5. Localization & CJK IME Safety

- Localize **every** user-facing string (including default prop labels and placeholders) through `vmux_ui::i18n::translate` across **all 15 bundled locales** (`crates/sdk/vmux_i18n/locales/*.ftl`). Zero hardcoded English fallbacks.
- Guard every custom `Enter` submission handler on text inputs with `vmux_ui::ime::use_ime_guard()` (`oncompositionstart`, `oncompositionend`, `if ime.swallows(&event) { return; }`) so CJK IME confirmation never submits prematurely.
- Every function returning `Element` must be a PascalCase `#[component]` with owned props (enforced workspace-wide by `naming_policy`).

## 6. Component Gallery (`vmux://ui/`)

- Co-locate a `<component>.stories.ron` file beside every component module under `crates/sdk/vmux_ui/src/components/`.
- Register each story in `crates/product/feature/vmux_gallery/src/catalog.rs` and localize preset labels (`gallery-preset-<kebab-name>`) in all 15 locales.
- Verify components in both Light and Dark themes plus presets before merging UI changes.
