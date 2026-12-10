import type { ReactNode, UIEvent } from "react";
import type { UiEventDef, UiStateDef, VirtualRange, VmuxClient } from "./index.js";

export interface VmuxProviderProps {
  client: VmuxClient;
  autoReady?: boolean;
  children?: ReactNode;
}

export interface UseVirtualRangeOptions {
  itemCount: number;
  itemHeight: number;
  viewportHeight?: number;
  overscan?: number;
  measuredHeights?: Array<number | null | undefined>;
}

export interface UseVirtualRangeResult extends VirtualRange {
  readonly scrollTop: number;
  readonly onScroll: (event: UIEvent<HTMLElement>) => void;
}

export function VmuxProvider(props: VmuxProviderProps): ReactNode;

export function useVmuxClient(): VmuxClient;

export function useUiState<TState, TUpdate = TState>(
  stateDef: UiStateDef<TState, TUpdate>,
): TState;

export function useSendUiEvent<TPayload>(
  eventDef: UiEventDef<TPayload>,
): (payload?: TPayload) => Promise<void>;

export function useVirtualRange(options: UseVirtualRangeOptions): UseVirtualRangeResult;
