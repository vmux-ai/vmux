# `@vmux/sdk`

Zero-dependency JavaScript & TypeScript SDK for connecting JS web/desktop UIs (vanilla JS, React, Vite, Next.js) to a Vmux Rust Bevy ECS Host using the same `UiState` and `UiEvent` contracts as Rust Dioxus pages.

## Install

```bash
npm install @vmux/sdk
```

## Architecture

- **Host → UI (`UiState`)**: Rust systems push canonical state through `UiStateWriter<S>` with the standard `UiPlugin<States, Events>`. Surfaces opt into JSON wire format via `UiSurface::new(...).json()` (`UiWireFormat::Json`), serializing snapshots and incremental updates to JSON envelopes (`{ id, version, kind: "snapshot" | "updates", payload }`) emitted as `UiEmitJsonEvent` (while Rust Dioxus surfaces stay on `UiWireFormat::Binary` / `UiEmitEvent`).
- **UI → Host (`UiEvent`)**: JS calls `client.send(EventDef, payload)`. Transports deliver `UiReceiveRaw::from_json(...)` directly into `UiIpcPlugin` so all existing `UiEventPermissions`, `UiIpcBlocked`, and `(generation, revision, epoch)` authority checks apply identically to Rust and JS surfaces.
- **Pluggable Transports**: `createVmuxClient()` automatically selects:
  1. `window.vmux` (`vmuxBridgeTransport`) inside native Vmux WebViews
  2. `window.cef` (`cefTransport`) inside Vmux Desktop / Chromium panes
  3. `httpTransport({ baseUrl, token })` against `UiHttpBridgePlugin` (`/__vmux/ui/{ready,event,poll}` — enforces a per-session `x-vmux-token` / Bearer capability token, explicit `allowed_origins` CORS allowlist, and loopback `Host` validation) for Vite / Next.js dev servers and standalone browsers

## Quickstart (Vanilla JS / TypeScript)

```ts
import { createVmuxClient, defineUiEvent, defineUiState } from "@vmux/sdk";

const TodoUiState = defineUiState<{ items: { id: number; title: string; done: boolean }[]; remaining: number }>({
  id: "todo_ui_state@1",
  initial: { items: [], remaining: 0 },
});

const AddTodo = defineUiEvent<{ title: string }>({ id: "add_todo@1" });

const client = createVmuxClient({
  // Optional: point at your local Rust host during Vite dev server iteration
  baseUrl: "http://127.0.0.1:3030",
});

client.subscribe(TodoUiState, (state) => {
  console.log("Remaining:", state.remaining, state.items);
});

await client.ready();
await client.send(AddTodo, { title: "Build with Vmux JS SDK" });
```

## React Hooks (`@vmux/sdk/react`)

```tsx
import { createVmuxClient } from "@vmux/sdk";
import { VmuxProvider, useSendUiEvent, useUiState } from "@vmux/sdk/react";

const client = createVmuxClient();

function TodoCounter() {
  const state = useUiState(TodoUiState);
  const addTodo = useSendUiEvent(AddTodo);
  return <button onClick={() => addTodo({ title: "New task" })}>Remaining: {state.remaining}</button>;
}

export function App() {
  return (
    <VmuxProvider client={client}>
      <TodoCounter />
    </VmuxProvider>
  );
}
```

## Runnable Tauri-Style Todo Example

Run the Rust Bevy ECS Host paired with the pure JS Todo frontend:

```bash
cargo run --manifest-path examples/Cargo.toml --features js-sdk --example js_todo
```

Then open `http://127.0.0.1:3030` in Vmux Browser or any browser.

## 1-Line Queries, Pagination & Virtualization

`@vmux/sdk` provides TanStack-style `useQuery`, `useInfiniteQuery`, and `useMutation` backed by Vmux's Rust ECS `UiState` + `UiEvent` contracts:

```tsx
import { defineInfiniteQuery, defineMutation, defineQuery, paginationWindow } from "@vmux/sdk";
import { useInfiniteQuery, useMutation, useQuery, useVirtualRange } from "@vmux/sdk/react";

const ItemsQuery = defineQuery<Item[], { projectId: string }>({ id: "items@1" });
const FeedQuery = defineInfiniteQuery<Item[], string>({ id: "feed@1" });
const RenameItem = defineMutation<{ id: string; title: string }, Item>({ id: "rename_item@1" });

function ProjectItems({ projectId }: { projectId: string }) {
  const { data, isLoading, isRefreshing, refetch } = useQuery(ItemsQuery, { projectId });
  const { pages, hasNext, isLoadingMore, fetchNext } = useInfiniteQuery(FeedQuery, projectId);
  const { mutate, isPending } = useMutation(RenameItem);
  const { start, end, totalHeight, offsetTop, onScroll } = useVirtualRange({
    itemCount: data?.length ?? 0,
    itemHeight: 40,
    viewportHeight: 320,
  });
  const pageSlots = paginationWindow(currentPage, totalPages);
}
```

## Testing & Packaging

```bash
cd packages/vmux-js && npm test && npm run pack:check
```

## License

Dual-licensed under `MIT OR Apache-2.0`.
