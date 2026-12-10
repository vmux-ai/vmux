import {
  createContext,
  createElement,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useState,
  useSyncExternalStore,
} from "react";
import {
  computeVirtualRange,
  createInfiniteQueryView,
  createQueryView,
} from "./index.js";

const VmuxClientContext = createContext(null);

function stableKey(key) {
  if (key === undefined) {
    return "undefined";
  }
  try {
    return JSON.stringify(key);
  } catch {
    return String(key);
  }
}

export function VmuxProvider({ client, autoReady = true, children }) {
  useEffect(() => {
    if (autoReady) {
      void client.ready();
    }
  }, [client, autoReady]);

  return createElement(VmuxClientContext.Provider, { value: client }, children);
}

export function useVmuxClient() {
  const client = useContext(VmuxClientContext);
  if (!client) {
    throw new Error("useVmuxClient must be used within a <VmuxProvider client={...}>");
  }
  return client;
}

export function useUiState(stateDef) {
  const client = useVmuxClient();
  const subscribe = useCallback(
    (onStoreChange) => client.subscribe(stateDef, () => onStoreChange()),
    [client, stateDef],
  );
  const getSnapshot = useCallback(() => client.getSnapshot(stateDef), [client, stateDef]);
  return useSyncExternalStore(subscribe, getSnapshot, getSnapshot);
}

export function useSendUiEvent(eventDef) {
  const client = useVmuxClient();
  return useCallback((payload) => client.send(eventDef, payload), [client, eventDef]);
}

export function useQuery(queryDef, key, options = {}) {
  const enabled = options.enabled ?? true;
  const client = useVmuxClient();
  const snapshot = useUiState(queryDef.state);
  const keyHash = stableKey(key);

  useEffect(() => {
    if (!enabled) {
      return;
    }
    void client.send(queryDef.fetchEvent, { key, force: false });
  }, [client, queryDef, keyHash, enabled]);

  const refetch = useCallback(
    () => client.send(queryDef.fetchEvent, { key, force: true }),
    [client, queryDef, keyHash],
  );
  const invalidate = useCallback(
    () => client.send(queryDef.invalidateEvent, { key }),
    [client, queryDef, keyHash],
  );
  const cancel = useCallback(
    () => client.send(queryDef.cancelEvent, { key }),
    [client, queryDef, keyHash],
  );

  const view = useMemo(() => createQueryView(snapshot), [snapshot]);
  return useMemo(
    () => ({ ...view, refetch, invalidate, cancel }),
    [view, refetch, invalidate, cancel],
  );
}

export function useInfiniteQuery(queryDef, key, options = {}) {
  const enabled = options.enabled ?? true;
  const client = useVmuxClient();
  const snapshot = useUiState(queryDef.state);
  const keyHash = stableKey(key);

  useEffect(() => {
    if (!enabled) {
      return;
    }
    void client.send(queryDef.fetchEvent, { key, force: false });
  }, [client, queryDef, keyHash, enabled]);

  const refetch = useCallback(
    () => client.send(queryDef.fetchEvent, { key, force: true }),
    [client, queryDef, keyHash],
  );
  const fetchNext = useCallback(
    () => client.send(queryDef.nextPageEvent, { key }),
    [client, queryDef, keyHash],
  );
  const fetchPrevious = useCallback(
    () => client.send(queryDef.prevPageEvent, { key }),
    [client, queryDef, keyHash],
  );
  const invalidate = useCallback(
    () => client.send(queryDef.invalidateEvent, { key }),
    [client, queryDef, keyHash],
  );

  const view = useMemo(() => createInfiniteQueryView(snapshot), [snapshot]);
  return useMemo(
    () => ({ ...view, refetch, fetchNext, fetchPrevious, invalidate }),
    [view, refetch, fetchNext, fetchPrevious, invalidate],
  );
}

export function useMutation(mutationDef) {
  const client = useVmuxClient();
  const snapshot = useUiState(mutationDef.state);
  const status = snapshot?.status ?? "idle";

  const mutate = useCallback(
    (input, options = {}) =>
      client.send(mutationDef.triggerEvent, {
        input,
        rollback: options.rollback,
        invalidateTags: options.invalidateTags,
      }),
    [client, mutationDef],
  );

  return useMemo(
    () => ({
      mutate,
      status,
      data: snapshot?.data ?? null,
      error: snapshot?.error ?? null,
      isPending: status === "pending" || status === "running",
      isSuccess: status === "succeeded",
      isError: status === "failed",
    }),
    [mutate, status, snapshot],
  );
}

export function useQueryView(stateDef, select) {
  const state = useUiState(stateDef);
  return useMemo(() => createQueryView(select ? select(state) : state), [state, select]);
}

export function useInfiniteQueryView(stateDef, select) {
  const state = useUiState(stateDef);
  return useMemo(() => createInfiniteQueryView(select ? select(state) : state), [state, select]);
}

export function useVirtualRange({
  itemCount,
  itemHeight,
  viewportHeight = 320,
  overscan = 4,
  measuredHeights,
}) {
  const [scrollTop, setScrollTop] = useState(0);
  const [measuredViewport, setMeasuredViewport] = useState(viewportHeight);

  const onScroll = useCallback((event) => {
    const target = event?.currentTarget;
    if (!target) {
      return;
    }
    const nextTop = Math.max(0, Number(target.scrollTop) || 0);
    setScrollTop(nextTop);
    const nextViewport = Number(target.clientHeight) || 0;
    if (nextViewport > 0) {
      setMeasuredViewport((prev) => (Math.abs(prev - nextViewport) >= 1 ? nextViewport : prev));
    }
  }, []);

  const range = useMemo(
    () =>
      computeVirtualRange({
        itemCount,
        itemHeight,
        scrollTop,
        viewportHeight: measuredViewport > 0 ? measuredViewport : viewportHeight,
        overscan,
        measuredHeights,
      }),
    [itemCount, itemHeight, scrollTop, measuredViewport, viewportHeight, overscan, measuredHeights],
  );

  return { ...range, scrollTop, onScroll };
}
