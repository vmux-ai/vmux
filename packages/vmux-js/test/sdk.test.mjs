import assert from "node:assert/strict";
import fs from "node:fs";
import http from "node:http";
import path from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";

import * as sdk from "../src/index.js";
import {
  PAGE_READY_EVENT_ID,
  cefTransport,
  computeDropPlacement,
  computeSplitSizes,
  computeVirtualRange,
  createVmuxClient,
  defineUiEvent,
  defineUiState,
  filterAndSortRows,
  highlightMatches,
  httpTransport,
  memoryTransport,
  paginationWindow,
  vmuxBridgeTransport,
} from "../src/index.js";

const TodoState = defineUiState({
  id: "todo_ui@1",
  initial: { items: [], filter: "all", remaining: 0 },
});

const PatchState = defineUiState({
  id: "patch_ui@1",
  initial: { count: 0, log: [] },
  apply(prev, updates) {
    let count = prev.count;
    const log = [...prev.log];
    for (const patch of updates) {
      if (typeof patch.delta === "number") {
        count += patch.delta;
      }
      if (typeof patch.note === "string") {
        log.push(patch.note);
      }
    }
    return { count, log };
  },
});

const AddTodo = defineUiEvent({ id: "add_todo@1" });

test("memoryTransport delivers snapshots, folds incremental updates, and sends UiEvents", async () => {
  const transport = memoryTransport();
  const client = createVmuxClient({ transport });
  assert.equal(client.transportName, "memory");

  const observed = [];
  const unsub = client.subscribe(PatchState, (state) => observed.push(state));
  await client.ready();
  assert.equal(transport.readyCount, 1);

  transport.pushSnapshot("patch_ui@1", { count: 10, log: ["init"] });
  assert.deepEqual(client.getSnapshot(PatchState), { count: 10, log: ["init"] });

  transport.pushUpdates("patch_ui@1", [{ delta: 3 }, { delta: -1, note: "adjusted" }]);
  assert.deepEqual(client.getSnapshot(PatchState), { count: 12, log: ["init", "adjusted"] });
  assert.equal(observed.length, 2);

  await client.send(AddTodo, { title: "Ship JS SDK" });
  assert.deepEqual(transport.sent, [{ id: "add_todo@1", payload: { title: "Ship JS SDK" } }]);

  unsub();
  client.dispose();
});

test("defineUiState default apply merges automatic field-level delta patches", () => {
  const transport = memoryTransport();
  const client = createVmuxClient({ transport });
  const unsub = client.subscribe(TodoState, () => {});

  transport.pushSnapshot("todo_ui@1", {
    items: [{ id: 1, title: "Keep me" }],
    filter: "all",
    remaining: 1,
  });
  transport.pushUpdates("todo_ui@1", [{ remaining: 0 }, { filter: null }]);

  assert.deepEqual(client.getSnapshot(TodoState), {
    items: [{ id: 1, title: "Keep me" }],
    filter: null,
    remaining: 0,
  });

  unsub();
  client.dispose();
});

test("cefTransport bridges window.cef.listen and window.cef.emit", async () => {
  const emitted = [];
  const handlers = new Map();
  const fakeCef = {
    emit(msg) {
      emitted.push(msg);
    },
    listen(id, cb) {
      handlers.set(id, cb);
    },
  };
  const client = createVmuxClient({ transport: cefTransport(fakeCef) });
  assert.equal(client.transportName, "cef");

  let latest = null;
  const unsub = client.subscribe(TodoState, (state) => {
    latest = state;
  });
  await client.ready();
  await client.send(AddTodo, { title: "Try CEF" });

  assert.deepEqual(emitted, [
    { id: PAGE_READY_EVENT_ID, payload: {} },
    { id: "add_todo@1", payload: { title: "Try CEF" } },
  ]);

  handlers.get("todo_ui@1")(
    JSON.stringify({
      id: "todo_ui@1",
      version: 1,
      kind: "snapshot",
      payload: { items: [{ id: 1, title: "Try CEF", done: false }], filter: "all", remaining: 1 },
    }),
  );
  assert.equal(latest.remaining, 1);
  assert.equal(latest.items[0].title, "Try CEF");

  unsub();
  client.dispose();
});

test("vmuxBridgeTransport bridges window.vmux native webview API", async () => {
  const emitted = [];
  const handlers = new Map();
  const fakeBridge = {
    emit(id, payload) {
      emitted.push({ id, payload });
    },
    listen(id, cb) {
      handlers.set(id, cb);
      return () => handlers.delete(id);
    },
  };
  const client = createVmuxClient({ transport: vmuxBridgeTransport(fakeBridge) });
  let latest = null;
  const unsub = client.subscribe(TodoState, (state) => {
    latest = state;
  });
  await client.ready();
  await client.send(AddTodo, { title: "Native WebView" });
  handlers.get("todo_ui@1")({
    id: "todo_ui@1",
    version: 1,
    kind: "snapshot",
    payload: { items: [], filter: "active", remaining: 0 },
  });
  assert.equal(latest.filter, "active");
  assert.equal(emitted[0].id, PAGE_READY_EVENT_ID);
  assert.equal(emitted[1].id, "add_todo@1");
  unsub();
  assert.equal(handlers.size, 0);
  client.dispose();
});

test("httpTransport round-trips ready, poll, and event against a live HTTP bridge", async () => {
  let cursor = 0;
  const frames = [];
  const items = [];
  const pushState = () => {
    cursor += 1;
    frames.push({
      cursor,
      envelope: {
        id: "todo_ui@1",
        version: 1,
        kind: "snapshot",
        payload: {
          items: items.map((item) => ({ ...item })),
          filter: "all",
          remaining: items.filter((item) => !item.done).length,
        },
      },
    });
  };

  const expectedToken = "secret-session-token";
  const server = http.createServer((req, res) => {
    const url = new URL(req.url, "http://127.0.0.1");
    res.setHeader("content-type", "application/json");
    if (req.headers["x-vmux-token"] !== expectedToken) {
      res.statusCode = 401;
      res.end("{}");
      return;
    }
    if (req.method === "POST" && url.pathname === "/__vmux/ui/ready") {
      pushState();
      res.end(JSON.stringify({ ok: true }));
      return;
    }
    if (req.method === "POST" && url.pathname === "/__vmux/ui/event") {
      let raw = "";
      req.on("data", (chunk) => {
        raw += chunk;
      });
      req.on("end", () => {
        const msg = JSON.parse(raw);
        if (msg.id === "add_todo@1") {
          items.push({ id: items.length + 1, title: msg.payload.title, done: false });
          pushState();
        }
        res.end(JSON.stringify({ ok: true }));
      });
      return;
    }
    if (req.method === "GET" && url.pathname === "/__vmux/ui/poll") {
      const since = Number(url.searchParams.get("since") ?? 0);
      const pending = frames.filter((f) => f.cursor > since).map((f) => f.envelope);
      res.end(JSON.stringify({ cursor, frames: pending }));
      return;
    }
    res.statusCode = 404;
    res.end("{}");
  });

  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  const addr = server.address();
  const baseUrl = `http://127.0.0.1:${addr.port}`;

  try {
    assert.throws(() => httpTransport({ baseUrl: "javascript:alert(1)" }), /http:\/\/ or https:\/\//);

    const transport = httpTransport({ baseUrl, token: expectedToken, pollIntervalMs: 5000 });
    const client = createVmuxClient({ transport });
    const updates = [];
    const unsub = client.subscribe(TodoState, (state) => updates.push(state));

    await client.ready();
    assert.equal(client.getSnapshot(TodoState).remaining, 0);

    await client.send(AddTodo, { title: "Buy oat milk" });
    assert.equal(client.getSnapshot(TodoState).remaining, 1);
    assert.equal(client.getSnapshot(TodoState).items[0].title, "Buy oat milk");
    assert.equal(updates.length, 2);

    unsub();
    client.dispose();
  } finally {
    await new Promise((resolve) => server.close(resolve));
  }
});

test("httpTransport hydrates late subscribers, recovers from server restart, and coalesces in-flight polls", async () => {
  const AlphaState = defineUiState({
    id: "alpha@1",
    initial: { text: "" },
    apply: (s, u) => ({ ...s, ...u }),
  });
  const BetaState = defineUiState({
    id: "beta@1",
    initial: { text: "" },
    apply: (s, u) => ({ ...s, ...u }),
  });

  let epoch = "epoch-1";
  let cursor = 0;
  let frames = [];
  let readyCalls = 0;
  let releaseFirstPoll = null;
  let firstPollHeld = false;

  const pushBoth = (tag) => {
    cursor += 1;
    frames.push({
      cursor,
      envelope: { id: "alpha@1", version: 1, kind: "snapshot", payload: { text: `alpha-${tag}` } },
    });
    cursor += 1;
    frames.push({
      cursor,
      envelope: { id: "beta@1", version: 1, kind: "snapshot", payload: { text: `beta-${tag}` } },
    });
  };

  const mockFetch = async (url, init) => {
    const parsed = new URL(url, "http://127.0.0.1:3030");
    if (init.method === "POST" && parsed.pathname === "/__vmux/ui/ready") {
      readyCalls += 1;
      pushBoth(readyCalls === 1 ? "v1" : "v2");
      return { ok: true, status: 200, async json() { return { ok: true }; } };
    }
    if (init.method === "POST" && parsed.pathname === "/__vmux/ui/event") {
      cursor += 1;
      frames.push({
        cursor,
        envelope: { id: "alpha@1", version: 1, kind: "snapshot", payload: { text: "alpha-after-send" } },
      });
      return { ok: true, status: 200, async json() { return { ok: true }; } };
    }
    if (init.method === "GET" && parsed.pathname === "/__vmux/ui/poll") {
      if (firstPollHeld) {
        firstPollHeld = false;
        await new Promise((resolve) => {
          releaseFirstPoll = resolve;
        });
      }
      const since = Number(parsed.searchParams.get("since") ?? 0);
      const snapshotCursor = cursor;
      const snapshotEpoch = epoch;
      const reset = since > snapshotCursor;
      const pending = frames
        .filter((f) => f.cursor > since)
        .map((f) => f.envelope);
      return {
        ok: true,
        status: 200,
        async json() {
          return {
            cursor: snapshotCursor,
            epoch: snapshotEpoch,
            reset,
            frames: pending,
          };
        },
      };
    }
    return { ok: false, status: 404, async json() { return {}; } };
  };

  const transport = httpTransport({
    baseUrl: "http://127.0.0.1:3030",
    token: "tok",
    pollIntervalMs: 60000,
    fetch: mockFetch,
  });
  const client = createVmuxClient({ transport });
  try {
    const unsubA = client.subscribe(AlphaState, () => {});
    await client.ready();
    assert.equal(client.getSnapshot(AlphaState).text, "alpha-v1");

    const lateSeen = [];
    const unsubB = client.subscribe(BetaState, (s) => lateSeen.push(s.text));
    assert.equal(client.getSnapshot(BetaState).text, "beta-v1");
    assert.deepEqual(lateSeen, ["beta-v1"]);

    firstPollHeld = true;
    const bgPoll = transport.pollNow();
    const sendPromise = client.send("bump@1", {});
    releaseFirstPoll();
    await Promise.all([bgPoll, sendPromise]);
    assert.equal(client.getSnapshot(AlphaState).text, "alpha-after-send");

    epoch = "epoch-2";
    cursor = 0;
    frames = [];
    await transport.pollNow();
    assert.equal(readyCalls, 2);
    assert.equal(client.getSnapshot(AlphaState).text, "alpha-v2");
    assert.equal(client.getSnapshot(BetaState).text, "beta-v2");

    unsubA();
    unsubB();
  } finally {
    client.dispose();
  }
});

test("paginationWindow produces balanced ellipsis ranges matching Rust PaginationWindow", () => {
  assert.deepEqual(paginationWindow(1, 0), []);
  assert.deepEqual(paginationWindow(1, 1), [1]);
  assert.deepEqual(paginationWindow(3, 7), [1, 2, 3, 4, 5, 6, 7]);
  assert.deepEqual(paginationWindow(1, 12), [1, 2, 3, 4, 5, null, 12]);
  assert.deepEqual(paginationWindow(6, 12), [1, null, 5, 6, 7, null, 12]);
  assert.deepEqual(paginationWindow(12, 12), [1, null, 8, 9, 10, 11, 12]);
  assert.deepEqual(paginationWindow(99, 12), paginationWindow(12, 12));
});

test("computeVirtualRange windows fixed and variable measured heights", () => {
  assert.deepEqual(computeVirtualRange({ itemCount: 0, itemHeight: 40, scrollTop: 50, viewportHeight: 200 }), {
    start: 0,
    end: 0,
    totalHeight: 0,
    offsetTop: 0,
  });

  const middle = computeVirtualRange({
    itemCount: 100,
    itemHeight: 40,
    scrollTop: 1000,
    viewportHeight: 200,
    overscan: 2,
  });
  assert.deepEqual(middle, { start: 23, end: 32, totalHeight: 4000, offsetTop: 920 });

  const variable = computeVirtualRange({
    itemCount: 5,
    itemHeight: 40,
    scrollTop: 150,
    viewportHeight: 90,
    overscan: 1,
    measuredHeights: [100, null, 80, null, null],
  });
  assert.deepEqual(variable, { start: 1, end: 5, totalHeight: 300, offsetTop: 100 });
});

test("package.json publish metadata and license files stay aligned with workspace version", () => {
  const pkgDir = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
  const repoRoot = path.resolve(pkgDir, "..", "..");
  const pkg = JSON.parse(fs.readFileSync(path.join(pkgDir, "package.json"), "utf8"));
  const cargoToml = fs.readFileSync(path.join(repoRoot, "Cargo.toml"), "utf8");
  const versionMatch = cargoToml.match(/^\[workspace\.package\][\s\S]*?^version\s*=\s*"([^"]+)"/m);
  assert.ok(versionMatch, "root Cargo.toml must declare [workspace.package] version");
  assert.equal(pkg.name, "@vmux/sdk");
  assert.equal(pkg.version, versionMatch[1]);
  assert.equal(pkg.license, "MIT OR Apache-2.0");
  assert.equal(pkg.publishConfig?.access, "public");
  assert.ok(fs.existsSync(path.join(pkgDir, "LICENSE-MIT")));
  assert.ok(fs.existsSync(path.join(pkgDir, "LICENSE-APACHE")));
  assert.ok(pkg.files.includes("LICENSE-MIT"));
  assert.ok(pkg.files.includes("LICENSE-APACHE"));
});

test("JS SDK stays a dumb client without client-side query/mutation orchestration", () => {
  const pkgDir = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
  const reactSource = fs.readFileSync(path.join(pkgDir, "src/react.js"), "utf8");
  for (const forbidden of [
    "defineQuery",
    "defineInfiniteQuery",
    "defineMutation",
    "createQueryView",
    "createInfiniteQueryView",
  ]) {
    assert.equal(
      forbidden in sdk,
      false,
      `@vmux/sdk must not export client-side data orchestration helper ${forbidden}; own query lifecycle in Rust ECS (vmux_query)`,
    );
  }
  for (const forbiddenHook of [
    "export function useQuery(",
    "export function useInfiniteQuery(",
    "export function useMutation(",
    "export function useQueryView(",
    "export function useInfiniteQueryView(",
  ]) {
    assert.equal(
      reactSource.includes(forbiddenHook),
      false,
      `@vmux/sdk/react must stay a dumb client without ${forbiddenHook}`,
    );
  }
});

test("stateless UI math helpers cover table filtering/sorting, split clamping, drop placement, and match highlighting", () => {
  const cols = [{ id: "name" }, { id: "tier" }];
  const rows = [
    { cells: ["vmux_ui", "sdk"] },
    { cells: ["vmux_query", "sdk"] },
    { cells: ["vmux_desktop", "product"] },
  ];
  assert.deepEqual(
    filterAndSortRows(cols, rows, {
      filter: "SDK",
      sort: { columnId: "name", direction: "descending" },
    }),
    [0, 1],
  );
  assert.deepEqual(
    filterAndSortRows(cols, rows, {
      sort: { columnId: "name", direction: "ascending" },
    }),
    [2, 1, 0],
  );

  const clamped = computeSplitSizes(0.9, 0.2, { minRatio: 0.2, maxRatio: 0.8 });
  assert.equal(clamped.primary, 0.8);
  assert.ok(Math.abs(clamped.secondary - 0.2) < 1e-9);

  assert.equal(computeDropPlacement(5, 40), "before");
  assert.equal(computeDropPlacement(25, 40), "after");
  assert.equal(computeDropPlacement(20, 40, { allowInside: true }), "inside");
  assert.equal(computeDropPlacement(5, 40, { allowInside: true }), "before");
  assert.equal(computeDropPlacement(35, 40, { allowInside: true }), "after");

  assert.deepEqual(highlightMatches("Vmux Query Engine", "query"), [
    { text: "Vmux ", matched: false },
    { text: "Query", matched: true },
    { text: " Engine", matched: false },
  ]);
  assert.deepEqual(highlightMatches("abc", ""), [{ text: "abc", matched: false }]);
});

test("httpTransport long-poll mode sends wait_ms, delivers pushed frames, and aborts on dispose", async () => {
  const PushState = defineUiState({
    id: "push_ui@1",
    initial: { step: 0 },
  });
  const seenWaitParams = [];
  let aborted = false;
  let resolvePush = null;
  let pollCalls = 0;

  const mockFetch = (url, init) => {
    const parsed = new URL(url, "http://127.0.0.1:3030");
    if (init.method === "GET" && parsed.pathname === "/__vmux/ui/poll") {
      pollCalls += 1;
      const wait = parsed.searchParams.get("wait_ms");
      seenWaitParams.push(wait);
      if (pollCalls === 1) {
        return new Promise((resolve) => {
          resolvePush = () =>
            resolve({
              ok: true,
              status: 200,
              async json() {
                return {
                  cursor: 1,
                  epoch: "ep-1",
                  reset: false,
                  frames: [
                    {
                      id: "push_ui@1",
                      version: 1,
                      kind: "snapshot",
                      payload: { step: 7 },
                    },
                  ],
                };
              },
            });
        });
      }
      return new Promise((_, reject) => {
        init.signal?.addEventListener("abort", () => {
          aborted = true;
          reject(new Error("aborted"));
        });
      });
    }
    return Promise.resolve({ ok: true, status: 200, async json() { return { ok: true }; } });
  };

  const transport = httpTransport({
    baseUrl: "http://127.0.0.1:3030",
    token: "tok",
    waitMs: 15000,
    fetch: mockFetch,
  });
  const client = createVmuxClient({ transport });
  const received = [];
  const unsub = client.subscribe(PushState, (state) => received.push(state.step));

  await new Promise((resolve) => setTimeout(resolve, 10));
  assert.equal(seenWaitParams[0], "15000");
  resolvePush();
  await new Promise((resolve) => setTimeout(resolve, 20));
  assert.deepEqual(received, [7]);
  assert.equal(seenWaitParams[1], "15000");

  unsub();
  client.dispose();
  assert.equal(aborted, true);
});

test("httpTransport ignores stale concurrent poll responses, backs off on non-JSON 200, and avoids updates double-apply on remount", async () => {
  const CounterState = defineUiState({
    id: "inc_counter@1",
    initial: { total: 0 },
    apply: (prev, updates) => ({
      total: updates.reduce((acc, u) => acc + u.delta, prev.total),
    }),
  });

  let resolvePoll1;
  let resolvePoll2;
  let pollCalls = 0;
  let readyCalls = 0;
  const mockFetch = (url) => {
    if (url.includes("/__vmux/ui/ready")) {
      readyCalls += 1;
      return Promise.resolve({ ok: true, status: 200, async json() { return { ok: true }; } });
    }
    if (url.includes("/__vmux/ui/poll")) {
      pollCalls += 1;
      if (pollCalls === 1) {
        return new Promise((resolve) => {
          resolvePoll1 = () =>
            resolve({
              ok: true,
              status: 200,
              async json() {
                return {
                  epoch: "e1",
                  cursor: 1,
                  reset: false,
                  frames: [{ id: "inc_counter@1", version: 1, kind: "updates", payload: [{ delta: 5 }] }],
                };
              },
            });
        });
      }
      if (pollCalls === 2) {
        return new Promise((resolve) => {
          resolvePoll2 = () =>
            resolve({
              ok: true,
              status: 200,
              async json() {
                return {
                  epoch: "e1",
                  cursor: 1,
                  reset: false,
                  frames: [{ id: "inc_counter@1", version: 1, kind: "updates", payload: [{ delta: 5 }] }],
                };
              },
            });
        });
      }
      return Promise.resolve({
        ok: true,
        status: 200,
        async json() {
          throw new SyntaxError("unexpected html");
        },
      });
    }
    return Promise.resolve({ ok: true, status: 200, async json() { return { ok: true }; } });
  };

  const transport = httpTransport({
    baseUrl: "http://127.0.0.1:3030",
    token: "tok",
    waitMs: 15000,
    pollIntervalMs: 80,
    fetch: mockFetch,
  });
  const client = createVmuxClient({ transport });
  const unsub1 = client.subscribe(CounterState, () => {});
  await new Promise((resolve) => setTimeout(resolve, 10));
  const manualPoll = transport.pollNow();
  await new Promise((resolve) => setTimeout(resolve, 10));
  resolvePoll1();
  resolvePoll2();
  await manualPoll;
  await new Promise((resolve) => setTimeout(resolve, 10));
  assert.equal(client.getSnapshot(CounterState).total, 5, "concurrent poll must not double-apply updates");
  assert.equal(readyCalls, 0, "concurrent poll must not trigger false cursor regression");

  const callsBeforeBadJson = pollCalls;
  await new Promise((resolve) => setTimeout(resolve, 40));
  assert.ok(
    pollCalls - callsBeforeBadJson <= 2,
    `non-JSON 200 must back off instead of 0ms spin (calls=${pollCalls - callsBeforeBadJson})`,
  );

  unsub1();
  const unsub2 = client.subscribe(CounterState, () => {});
  assert.equal(client.getSnapshot(CounterState).total, 5, "remounting updates-only subscriber must not double-apply cached updates");
  unsub2();
  client.dispose();
});
