import {
  createContext,
  createElement,
  useCallback,
  useContext,
  useEffect,
  useSyncExternalStore,
} from "react";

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
