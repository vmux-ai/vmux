# React + Vite + `@vmux/sdk` Starter

Dumb React client paired with a Rust Bevy ECS Host (`UiHttpBridgePlugin`).

```bash
# Quickstart: run the bundled JS Todo host example
vmux example js_todo

# Or scaffold a brand-new standalone project (generates [targets.frontend] in vmux.toml):
vmux new my_app --template react-vite
cd my_app && vmux serve

# Or adopt Vmux in an existing Vite/Next.js repo (auto-detects pnpm/bun/yarn/npm):
vmux init --js && vmux serve
```
