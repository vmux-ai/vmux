import type { ReactNode, UIEvent } from "react";
import type {
  InfiniteQueryView,
  InfiniteQueryViewSnapshot,
  QueryView,
  QueryViewSnapshot,
  UiEventDef,
  UiStateDef,
  VirtualRange,
  VmuxClient,
} from "./index.js";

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

export function useQueryView<TState, TData, TError = string, TUpdate = TState>(
  stateDef: UiStateDef<TState, TUpdate>,
  select?: (state: TState) => QueryViewSnapshot<TData, TError>,
): QueryView<TData, TError>;

export function useInfiniteQueryView<TState, TPage, TError = string, TUpdate = TState>(
  stateDef: UiStateDef<TState, TUpdate>,
  select?: (state: TState) => InfiniteQueryViewSnapshot<TPage, TError>,
): InfiniteQueryView<TPage, TError>;

export function useVirtualRange(options: UseVirtualRangeOptions): UseVirtualRangeResult;
