# React + Vite + `@vmux/sdk` Starter

Dumb React client paired with a Rust Bevy ECS Host (`UiHttpBridgePlugin`).

```bash
# Terminal 1: start the Rust ECS Host
cargo run --manifest-path ../../../../examples/Cargo.toml --features js-sdk --example js_todo

# Terminal 2: start Vite dev server (proxies /__vmux to 127.0.0.1:3030)
npm install
npm run dev
```

Or scaffold a brand-new standalone project with:

```bash
vmux new my_app --template react-vite
```
