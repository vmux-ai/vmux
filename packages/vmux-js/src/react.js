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
