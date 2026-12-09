import type { ReactNode } from "react";
import type { UiEventDef, UiStateDef, VmuxClient } from "./index.js";

export interface VmuxProviderProps {
  client: VmuxClient;
  autoReady?: boolean;
  children?: ReactNode;
}

export function VmuxProvider(props: VmuxProviderProps): ReactNode;

export function useVmuxClient(): VmuxClient;

export function useUiState<TState, TUpdate = TState>(
  stateDef: UiStateDef<TState, TUpdate>,
): TState;

export function useSendUiEvent<TPayload>(
  eventDef: UiEventDef<TPayload>,
): (payload?: TPayload) => Promise<void>;
