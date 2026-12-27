export const PAGE_READY_EVENT_ID = "page_ready@1";

function applyDefaultUpdates(previous, updates) {
  if (!Array.isArray(updates) || updates.length === 0) {
    return previous;
  }
  let next = previous;
  for (const update of updates) {
    if (
      update !== null &&
      typeof update === "object" &&
      !Array.isArray(update) &&
      next !== null &&
      typeof next === "object" &&
      !Array.isArray(next)
    ) {
      next = { ...next, ...update };
    } else {
      next = update;
    }
  }
  return next;
}

export function defineUiState(spec) {
  if (!spec || typeof spec.id !== "string" || spec.id.length === 0) {
    throw new Error("defineUiState requires a non-empty id matching the Rust BinEvent::ID");
  }
  const apply = typeof spec.apply === "function" ? spec.apply : applyDefaultUpdates;
  return Object.freeze({
    id: spec.id,
    initial: spec.initial,
    apply,
  });
}

export function defineUiEvent(spec) {
  if (!spec || typeof spec.id !== "string" || spec.id.length === 0) {
    throw new Error("defineUiEvent requires a non-empty id matching the Rust BinEvent::ID");
  }
  return Object.freeze({ id: spec.id });
}

function parseEnvelope(raw, fallbackId) {
  let value = raw;
  if (typeof value === "string") {
    try {
      value = JSON.parse(value);
    } catch {
      return null;
    }
  }
  if (!value || typeof value !== "object") {
    return null;
  }
  const id = typeof value.id === "string" ? value.id : fallbackId;
  if (!id) {
    return null;
  }
  if (value.kind === "snapshot") {
    return {
      id,
      version: typeof value.version === "number" ? value.version : 1,
      kind: "snapshot",
      payload: value.payload,
    };
  }
  if (value.kind === "updates" && Array.isArray(value.payload)) {
    return {
      id,
      version: typeof value.version === "number" ? value.version : 1,
      kind: "updates",
      payload: value.payload,
    };
  }
  return null;
}

export function vmuxBridgeTransport(bridge = globalThis?.vmux) {
  if (!bridge || typeof bridge.emit !== "function" || typeof bridge.listen !== "function") {
    throw new Error("window.vmux bridge is unavailable in this environment");
  }
  return {
    name: "vmux-bridge",
    ready() {
      return Promise.resolve(bridge.emit(PAGE_READY_EVENT_ID, {}));
    },
    send(id, payload) {
      return Promise.resolve(bridge.emit(id, payload ?? {}));
    },
    subscribe(id, onEnvelope) {
      const handler = (raw) => {
        const envelope = parseEnvelope(raw, id);
        if (envelope) {
          onEnvelope(envelope);
        }
      };
      const maybeUnsub = bridge.listen(id, handler);
      return () => {
        if (typeof maybeUnsub === "function") {
          maybeUnsub();
        }
      };
    },
    dispose() {},
  };
}

export function cefTransport(cef = globalThis?.cef) {
  if (!cef || typeof cef.emit !== "function" || typeof cef.listen !== "function") {
    throw new Error("window.cef bridge is unavailable in this environment");
  }
  const listenersById = new Map();
  let disposed = false;
  return {
    name: "cef",
    ready() {
      cef.emit({ id: PAGE_READY_EVENT_ID, payload: {} });
      return Promise.resolve();
    },
    send(id, payload) {
      cef.emit({ id, payload: payload ?? {} });
      return Promise.resolve();
    },
    subscribe(id, onEnvelope) {
      if (disposed) {
        return () => {};
      }
      let bucket = listenersById.get(id);
      if (!bucket) {
        bucket = new Set();
        listenersById.set(id, bucket);
        cef.listen(id, (raw) => {
          if (disposed) {
            return;
          }
          const envelope = parseEnvelope(raw, id);
          if (!envelope) {
            return;
          }
          for (const listener of bucket) {
            listener(envelope);
          }
        });
      }
      bucket.add(onEnvelope);
      return () => {
        bucket.delete(onEnvelope);
      };
    },
    dispose() {
      disposed = true;
      for (const bucket of listenersById.values()) {
        bucket.clear();
      }
      listenersById.clear();
    },
  };
}

function resolveBridgeToken(explicit) {
  if (typeof explicit === "string" && explicit.length > 0) {
    return explicit;
  }
  const meta = globalThis?.document?.querySelector?.('meta[name="vmux-token"]');
  const content = meta?.getAttribute?.("content");
  return typeof content === "string" && content.length > 0 ? content : null;
}

export function httpTransport(options = {}) {
  const baseUrl = String(options.baseUrl ?? "").replace(/\/+$/, "");
  if (baseUrl.length > 0 && !/^https?:\/\//i.test(baseUrl)) {
    throw new Error("httpTransport baseUrl must use http:// or https://");
  }
  const token = resolveBridgeToken(options.token);
  const pollIntervalMs = Number(options.pollIntervalMs ?? 50);
  const waitMs = Math.max(0, Math.min(25_000, Math.floor(Number(options.waitMs ?? 0) || 0)));
  const fetchImpl = options.fetch ?? globalThis.fetch?.bind(globalThis);
  if (typeof fetchImpl !== "function") {
    throw new Error("fetch is unavailable; provide options.fetch to httpTransport");
  }
  const authHeaders = (extra = {}) =>
    token ? { ...extra, "x-vmux-token": token } : { ...extra };
  const listenersById = new Map();
  const cachedById = new Map();
  let cursor = 0;
  let serverEpoch = null;
  let timer = null;
  let pollPromise = null;
  let needsFollowUp = false;
  let resyncing = false;
  let longPollRunning = false;
  let activeAbort = null;
  let disposed = false;

  const MAX_CACHED_UPDATES = 256;
  const cacheEnvelope = (envelope) => {
    if (envelope.kind === "snapshot") {
      cachedById.set(envelope.id, { snapshot: envelope, updates: [] });
      return;
    }
    if (envelope.kind === "updates") {
      const entry = cachedById.get(envelope.id);
      if (entry) {
        entry.updates.push(envelope);
        if (entry.updates.length > MAX_CACHED_UPDATES) {
          entry.updates.splice(0, entry.updates.length - MAX_CACHED_UPDATES);
        }
      } else {
        cachedById.set(envelope.id, { snapshot: null, updates: [envelope] });
      }
    }
  };

  const dispatchFrame = (raw) => {
    const envelope = parseEnvelope(raw);
    if (!envelope) {
      return;
    }
    cacheEnvelope(envelope);
    const bucket = listenersById.get(envelope.id);
    if (!bucket) {
      return;
    }
    for (const listener of bucket) {
      listener(envelope);
    }
  };

  const postReady = async () => {
    const response = await fetchImpl(`${baseUrl}/__vmux/ui/ready`, {
      method: "POST",
      headers: authHeaders({ "content-type": "application/json" }),
      body: "{}",
    });
    if (!response.ok) {
      throw new Error(`Vmux HTTP ready failed with status ${response.status}`);
    }
  };

  const runSinglePoll = async (requestWaitMs = 0) => {
    let shouldResync = false;
    let ok = false;
    const sentCursor = cursor;
    const controller =
      requestWaitMs > 0 && typeof AbortController === "function" ? new AbortController() : null;
    if (controller) {
      activeAbort = controller;
    }
    try {
      const waitSuffix = requestWaitMs > 0 ? `&wait_ms=${requestWaitMs}` : "";
      const init = {
        method: "GET",
        headers: authHeaders({ accept: "application/json" }),
      };
      if (controller) {
        init.signal = controller.signal;
      }
      const response = await fetchImpl(
        `${baseUrl}/__vmux/ui/poll?since=${sentCursor}${waitSuffix}`,
        init,
      );
      if (response.ok) {
        const data = await response.json();
        if (data && typeof data === "object") {
          ok = true;
          const epochChanged =
            data.epoch !== undefined &&
            data.epoch !== null &&
            serverEpoch !== null &&
            data.epoch !== serverEpoch;
          if (data.epoch !== undefined && data.epoch !== null) {
            serverEpoch = data.epoch;
          }
          const hasCursor = typeof data.cursor === "number";
          const cursorRegressed = hasCursor && data.cursor < sentCursor;
          if (epochChanged || data.reset === true || cursorRegressed) {
            cachedById.clear();
            cursor =
              data.reset === true && !epochChanged && !cursorRegressed && hasCursor
                ? data.cursor
                : 0;
            shouldResync = !resyncing;
          } else if (hasCursor && data.cursor > cursor) {
            const delta = data.cursor - cursor;
            cursor = data.cursor;
            if (Array.isArray(data.frames) && data.frames.length > 0) {
              const startIdx =
                sentCursor < cursor && data.frames.length > delta
                  ? data.frames.length - delta
                  : 0;
              for (let idx = startIdx; idx < data.frames.length; idx += 1) {
                dispatchFrame(data.frames[idx]);
              }
            }
          } else if (!hasCursor && Array.isArray(data.frames)) {
            for (const frame of data.frames) {
              dispatchFrame(frame);
            }
          }
        }
      }
    } catch {
    } finally {
      if (activeAbort === controller) {
        activeAbort = null;
      }
    }
    if (shouldResync && !disposed) {
      resyncing = true;
      try {
        await postReady();
        needsFollowUp = true;
      } catch {
      } finally {
        resyncing = false;
      }
    }
    return ok;
  };

  const hasSubscribers = () => {
    for (const bucket of listenersById.values()) {
      if (bucket.size > 0) {
        return true;
      }
    }
    return false;
  };

  const pollOnce = () => {
    if (disposed) {
      return Promise.resolve();
    }
    if (pollPromise) {
      needsFollowUp = true;
      return pollPromise.then(() => {
        if (disposed || !needsFollowUp) {
          return;
        }
        return pollOnce();
      });
    }
    pollPromise = (async () => {
      do {
        needsFollowUp = false;
        await runSinglePoll(0);
      } while (needsFollowUp && !disposed);
    })().finally(() => {
      pollPromise = null;
    });
    return pollPromise;
  };

  const runLongPollLoop = () => {
    if (longPollRunning || disposed) {
      return;
    }
    longPollRunning = true;
    void (async () => {
      while (!disposed && hasSubscribers()) {
        const ok = await runSinglePoll(waitMs);
        if (disposed || !hasSubscribers()) {
          break;
        }
        if (!ok) {
          await new Promise((resolve) => setTimeout(resolve, Math.max(50, pollIntervalMs)));
        }
      }
      longPollRunning = false;
    })();
  };

  const ensurePolling = () => {
    if (disposed) {
      return;
    }
    if (waitMs > 0) {
      runLongPollLoop();
      return;
    }
    if (timer !== null) {
      return;
    }
    void pollOnce();
    timer = setInterval(() => {
      void pollOnce();
    }, pollIntervalMs);
  };

  const stopPollingIfIdle = () => {
    if (hasSubscribers()) {
      return;
    }
    if (timer !== null) {
      clearInterval(timer);
      timer = null;
    }
    if (activeAbort) {
      activeAbort.abort();
      activeAbort = null;
    }
  };

  return {
    name: "http",
    async ready() {
      await postReady();
      if (!(waitMs > 0 && longPollRunning)) {
        await pollOnce();
      }
    },
    async send(id, payload) {
      const response = await fetchImpl(`${baseUrl}/__vmux/ui/event`, {
        method: "POST",
        headers: authHeaders({ "content-type": "application/json" }),
        body: JSON.stringify({ id, payload: payload ?? {} }),
      });
      if (!response.ok) {
        throw new Error(`Vmux HTTP event '${id}' failed with status ${response.status}`);
      }
      if (!(waitMs > 0 && longPollRunning)) {
        await pollOnce();
      }
    },
    subscribe(id, onEnvelope) {
      let bucket = listenersById.get(id);
      if (!bucket) {
        bucket = new Set();
        listenersById.set(id, bucket);
      }
      bucket.add(onEnvelope);
      const cached = cachedById.get(id);
      if (cached) {
        if (cached.snapshot) {
          onEnvelope(cached.snapshot);
        }
        for (const update of cached.updates) {
          onEnvelope(update);
        }
      }
      ensurePolling();
      return () => {
        bucket.delete(onEnvelope);
        stopPollingIfIdle();
      };
    },
    pollNow: pollOnce,
    dispose() {
      disposed = true;
      if (timer !== null) {
        clearInterval(timer);
        timer = null;
      }
      if (activeAbort) {
        activeAbort.abort();
        activeAbort = null;
      }
      listenersById.clear();
      cachedById.clear();
    },
  };
}

export function memoryTransport() {
  const listenersById = new Map();
  const sent = [];
  let readyCount = 0;
  return {
    name: "memory",
    sent,
    get readyCount() {
      return readyCount;
    },
    pushSnapshot(id, payload, version = 1) {
      const envelope = { id, version, kind: "snapshot", payload };
      const bucket = listenersById.get(id);
      if (!bucket) {
        return;
      }
      for (const listener of bucket) {
        listener(envelope);
      }
    },
    pushUpdates(id, updates, version = 1) {
      const envelope = { id, version, kind: "updates", payload: updates };
      const bucket = listenersById.get(id);
      if (!bucket) {
        return;
      }
      for (const listener of bucket) {
        listener(envelope);
      }
    },
    ready() {
      readyCount += 1;
      return Promise.resolve();
    },
    send(id, payload) {
      sent.push({ id, payload: payload ?? {} });
      return Promise.resolve();
    },
    subscribe(id, onEnvelope) {
      let bucket = listenersById.get(id);
      if (!bucket) {
        bucket = new Set();
        listenersById.set(id, bucket);
      }
      bucket.add(onEnvelope);
      return () => {
        bucket.delete(onEnvelope);
      };
    },
    dispose() {
      listenersById.clear();
    },
  };
}

export function detectTransport(options = {}) {
  if (options.transport) {
    return options.transport;
  }
  if (
    globalThis?.vmux &&
    typeof globalThis.vmux.emit === "function" &&
    typeof globalThis.vmux.listen === "function"
  ) {
    return vmuxBridgeTransport(globalThis.vmux);
  }
  if (
    globalThis?.cef &&
    typeof globalThis.cef.emit === "function" &&
    typeof globalThis.cef.listen === "function"
  ) {
    return cefTransport(globalThis.cef);
  }
  return httpTransport({
    baseUrl: options.baseUrl ?? "",
    token: options.token,
    pollIntervalMs: options.pollIntervalMs,
    waitMs: options.waitMs,
    fetch: options.fetch,
  });
}

export function createVmuxClient(options = {}) {
  const transport = detectTransport(options);
  const channels = new Map();

  const getOrCreateChannel = (stateDef) => {
    let channel = channels.get(stateDef.id);
    if (!channel) {
      channel = {
        def: stateDef,
        value: stateDef.initial,
        listeners: new Set(),
        unsubTransport: null,
      };
      channels.set(stateDef.id, channel);
    }
    return channel;
  };

  const attachChannel = (channel) => {
    if (!channel.unsubTransport) {
      const stateDef = channel.def;
      let replaying = true;
      let resetForUpdatesReplay = false;
      channel.unsubTransport = transport.subscribe(stateDef.id, (envelope) => {
        if (envelope.kind === "snapshot") {
          resetForUpdatesReplay = true;
          channel.value = envelope.payload;
        } else if (envelope.kind === "updates") {
          if (replaying && !resetForUpdatesReplay) {
            channel.value = stateDef.initial;
            resetForUpdatesReplay = true;
          }
          channel.value = stateDef.apply(channel.value, envelope.payload);
        } else {
          return;
        }
        for (const listener of channel.listeners) {
          listener(channel.value);
        }
      });
      replaying = false;
    }
  };

  return {
    get transportName() {
      return transport.name;
    },
    ready() {
      return transport.ready();
    },
    send(eventDef, payload) {
      const id = typeof eventDef === "string" ? eventDef : eventDef.id;
      return transport.send(id, payload ?? {});
    },
    getSnapshot(stateDef) {
      const channel = channels.get(stateDef.id);
      return channel ? channel.value : stateDef.initial;
    },
    subscribe(stateDef, listener) {
      const channel = getOrCreateChannel(stateDef);
      channel.listeners.add(listener);
      attachChannel(channel);
      return () => {
        channel.listeners.delete(listener);
        if (channel.listeners.size === 0 && channel.unsubTransport) {
          channel.unsubTransport();
          channel.unsubTransport = null;
        }
      };
    },
    dispose() {
      for (const channel of channels.values()) {
        if (channel.unsubTransport) {
          channel.unsubTransport();
          channel.unsubTransport = null;
        }
        channel.listeners.clear();
      }
      channels.clear();
      transport.dispose();
    },
  };
}

export function paginationWindow(currentPage, totalPages, siblingCount = 1) {
  const total = Math.max(0, Math.floor(Number(totalPages) || 0));
  if (total === 0) {
    return [];
  }
  const siblings = Math.max(0, Math.floor(Number(siblingCount) || 0));
  const current = Math.min(total, Math.max(1, Math.floor(Number(currentPage) || 1)));
  const maxVisible = siblings * 2 + 5;
  if (total <= maxVisible) {
    return Array.from({ length: total }, (_, idx) => idx + 1);
  }

  const leftSibling = Math.max(1, current - siblings);
  const rightSibling = Math.min(total, current + siblings);
  const showLeftDots = leftSibling > 2;
  const showRightDots = rightSibling < total - 1;

  if (!showLeftDots && showRightDots) {
    const leftEnd = siblings * 2 + 3;
    const slots = [];
    for (let page = 1; page <= leftEnd; page += 1) {
      slots.push(page);
    }
    slots.push(null, total);
    return slots;
  }

  if (showLeftDots && !showRightDots) {
    const rightCount = siblings * 2 + 3;
    const rightStart = Math.max(1, total - rightCount + 1);
    const slots = [1, null];
    for (let page = rightStart; page <= total; page += 1) {
      slots.push(page);
    }
    return slots;
  }

  const slots = [1, null];
  for (let page = leftSibling; page <= rightSibling; page += 1) {
    slots.push(page);
  }
  slots.push(null, total);
  return slots;
}

export function computeVirtualRange(options = {}) {
  const itemCount = Math.max(0, Math.floor(Number(options.itemCount) || 0));
  if (itemCount === 0) {
    return { start: 0, end: 0, totalHeight: 0, offsetTop: 0 };
  }
  const rawHeight = Number(options.itemHeight);
  const estimatedHeight = Number.isFinite(rawHeight) && rawHeight >= 1 ? rawHeight : 1;
  const overscan = Math.max(0, Math.floor(Number(options.overscan ?? 4) || 0));
  const rawTop = Number(options.scrollTop);
  const top = Number.isFinite(rawTop) && rawTop > 0 ? rawTop : 0;
  const rawViewport = Number(options.viewportHeight);
  const viewport = Number.isFinite(rawViewport) && rawViewport > 0 ? rawViewport : 0;
  const bottom = top + viewport;
  const measured = Array.isArray(options.measuredHeights) ? options.measuredHeights : [];

  const heightAt = (index) => {
    const h = measured[index];
    return typeof h === "number" && Number.isFinite(h) && h >= 1 ? h : estimatedHeight;
  };

  if (measured.length === 0) {
    const totalHeight = itemCount * estimatedHeight;
    const rawStart = Math.min(itemCount, Math.floor(top / estimatedHeight));
    const rawEnd = Math.min(itemCount, Math.ceil(bottom / estimatedHeight));
    const start = Math.max(0, rawStart - overscan);
    const end = Math.min(itemCount, rawEnd + overscan);
    return { start, end, totalHeight, offsetTop: start * estimatedHeight };
  }

  let offset = 0;
  let rawStart = itemCount;
  let rawEnd = itemCount;
  const offsets = new Array(itemCount + 1);
  offsets[0] = 0;
  for (let index = 0; index < itemCount; index += 1) {
    const next = offset + heightAt(index);
    offsets[index + 1] = next;
    if (rawStart === itemCount && next > top) {
      rawStart = index;
    }
    if (rawStart !== itemCount && offset >= bottom && rawEnd === itemCount) {
      rawEnd = index;
    }
    offset = next;
  }
  if (rawStart === itemCount) {
    rawStart = Math.max(0, itemCount - 1);
  }
  rawEnd = Math.max(rawEnd, Math.min(itemCount, rawStart + 1));
  const start = Math.max(0, rawStart - overscan);
  const end = Math.min(itemCount, rawEnd + overscan);
  return {
    start,
    end,
    totalHeight: offsets[itemCount],
    offsetTop: offsets[start],
  };
}

export function filterAndSortRows(columns, rows, options = {}) {
  const cols = Array.isArray(columns) ? columns : [];
  const items = Array.isArray(rows) ? rows : [];
  const needle = String(options.filter ?? "").trim().toLowerCase();
  const indices = [];
  for (let i = 0; i < items.length; i += 1) {
    const cells = Array.isArray(items[i]?.cells) ? items[i].cells : [];
    if (
      needle.length === 0 ||
      cells.some((cell) => String(cell ?? "").toLowerCase().includes(needle))
    ) {
      indices.push(i);
    }
  }
  const sort = options.sort;
  if (sort && typeof sort.columnId === "string") {
    const colIdx = cols.findIndex((col) => col?.id === sort.columnId);
    if (colIdx >= 0) {
      const dir = sort.direction === "descending" ? -1 : 1;
      indices.sort((a, b) => {
        const left = String(items[a]?.cells?.[colIdx] ?? "");
        const right = String(items[b]?.cells?.[colIdx] ?? "");
        if (left < right) return -dir;
        if (left > right) return dir;
        return a - b;
      });
    }
  }
  return indices;
}

export function computeSplitSizes(ratio, deltaRatio = 0, options = {}) {
  const minRatio = Number.isFinite(Number(options.minRatio)) ? Number(options.minRatio) : 0.15;
  const maxRatio = Number.isFinite(Number(options.maxRatio)) ? Number(options.maxRatio) : 0.85;
  const lo = Math.max(0.05, Math.min(0.95, minRatio));
  const hi = Math.max(lo, Math.min(0.95, maxRatio));
  const base = Number.isFinite(Number(ratio)) ? Number(ratio) : 0.5;
  const delta = Number.isFinite(Number(deltaRatio)) ? Number(deltaRatio) : 0;
  const primary = Math.min(hi, Math.max(lo, base + delta));
  return { primary, secondary: 1 - primary };
}

export function computeDropPlacement(pointerOffset, itemSize, options = {}) {
  const size = Number(itemSize);
  if (!Number.isFinite(size) || size <= 0) {
    return "after";
  }
  const ratio = Math.min(1, Math.max(0, (Number(pointerOffset) || 0) / size));
  if (options.allowInside) {
    if (ratio < 0.25) return "before";
    if (ratio > 0.75) return "after";
    return "inside";
  }
  return ratio < 0.5 ? "before" : "after";
}

export function highlightMatches(text, query) {
  const source = String(text ?? "");
  const needle = String(query ?? "").trim();
  if (source.length === 0) {
    return [];
  }
  if (needle.length === 0) {
    return [{ text: source, matched: false }];
  }
  const lowerSource = source.toLowerCase();
  const lowerNeedle = needle.toLowerCase();
  const segments = [];
  let cursor = 0;
  while (cursor < source.length) {
    const found = lowerSource.indexOf(lowerNeedle, cursor);
    if (found < 0) {
      segments.push({ text: source.slice(cursor), matched: false });
      break;
    }
    if (found > cursor) {
      segments.push({ text: source.slice(cursor, found), matched: false });
    }
    const end = found + lowerNeedle.length;
    segments.push({ text: source.slice(found, end), matched: true });
    cursor = end;
  }
  return segments;
}
