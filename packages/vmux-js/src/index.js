export const PAGE_READY_EVENT_ID = "page_ready@1";

export function defineUiState(spec) {
  if (!spec || typeof spec.id !== "string" || spec.id.length === 0) {
    throw new Error("defineUiState requires a non-empty id matching the Rust BinEvent::ID");
  }
  const apply =
    typeof spec.apply === "function"
      ? spec.apply
      : (previous, updates) => (updates.length > 0 ? updates[updates.length - 1] : previous);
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
      let bucket = listenersById.get(id);
      if (!bucket) {
        bucket = new Set();
        listenersById.set(id, bucket);
        cef.listen(id, (raw) => {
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
  let disposed = false;

  const cacheEnvelope = (envelope) => {
    if (envelope.kind === "snapshot") {
      cachedById.set(envelope.id, { snapshot: envelope, updates: [] });
      return;
    }
    if (envelope.kind === "updates") {
      const entry = cachedById.get(envelope.id);
      if (entry) {
        entry.updates.push(envelope);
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

  const runSinglePoll = async () => {
    let shouldResync = false;
    try {
      const response = await fetchImpl(`${baseUrl}/__vmux/ui/poll?since=${cursor}`, {
        method: "GET",
        headers: authHeaders({ accept: "application/json" }),
      });
      if (response.ok) {
        const data = await response.json();
        const epochChanged =
          data?.epoch !== undefined &&
          data?.epoch !== null &&
          serverEpoch !== null &&
          data.epoch !== serverEpoch;
        if (data?.epoch !== undefined && data?.epoch !== null) {
          serverEpoch = data.epoch;
        }
        const cursorRegressed = typeof data?.cursor === "number" && data.cursor < cursor;
        if (epochChanged || data?.reset === true || cursorRegressed) {
          cursor = 0;
          shouldResync = !resyncing;
        } else if (typeof data?.cursor === "number" && data.cursor > cursor) {
          cursor = data.cursor;
        }
        if (!shouldResync && Array.isArray(data?.frames)) {
          for (const frame of data.frames) {
            dispatchFrame(frame);
          }
        }
      }
    } catch {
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
        await runSinglePoll();
      } while (needsFollowUp && !disposed);
    })().finally(() => {
      pollPromise = null;
    });
    return pollPromise;
  };

  const ensurePolling = () => {
    if (timer !== null || disposed) {
      return;
    }
    void pollOnce();
    timer = setInterval(() => {
      void pollOnce();
    }, pollIntervalMs);
  };

  const stopPollingIfIdle = () => {
    let active = 0;
    for (const bucket of listenersById.values()) {
      active += bucket.size;
    }
    if (active === 0 && timer !== null) {
      clearInterval(timer);
      timer = null;
    }
  };

  return {
    name: "http",
    async ready() {
      await postReady();
      await pollOnce();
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
      await pollOnce();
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
      channel.unsubTransport = transport.subscribe(stateDef.id, (envelope) => {
        if (envelope.kind === "snapshot") {
          channel.value = envelope.payload;
        } else if (envelope.kind === "updates") {
          channel.value = stateDef.apply(channel.value, envelope.payload);
        } else {
          return;
        }
        for (const listener of channel.listeners) {
          listener(channel.value);
        }
      });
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
