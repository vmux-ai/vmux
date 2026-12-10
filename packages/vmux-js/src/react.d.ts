import type { ReactNode, UIEvent } from "react";
import type {
  InfiniteQueryDef,
  InfiniteQueryView,
  InfiniteQueryViewSnapshot,
  MutationDef,
  MutationStatus,
  QueryDef,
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

export interface UseQueryOptions {
  enabled?: boolean;
}

export interface UseQueryResult<TData, TError = string> extends QueryView<TData, TError> {
  readonly refetch: () => Promise<void>;
  readonly invalidate: () => Promise<void>;
  readonly cancel: () => Promise<void>;
}

export interface UseInfiniteQueryResult<TPage, TError = string>
  extends InfiniteQueryView<TPage, TError> {
  readonly refetch: () => Promise<void>;
  readonly fetchNext: () => Promise<void>;
  readonly fetchPrevious: () => Promise<void>;
  readonly invalidate: () => Promise<void>;
}

export interface MutateOptions<TRollback = unknown> {
  rollback?: TRollback;
  invalidateTags?: string[];
}

export interface UseMutationResult<TInput, TOutput = unknown, TError = string, TRollback = unknown> {
  readonly mutate: (input: TInput, options?: MutateOptions<TRollback>) => Promise<void>;
  readonly status: MutationStatus;
  readonly data: TOutput | null;
  readonly error: TError | null;
  readonly isPending: boolean;
  readonly isSuccess: boolean;
  readonly isError: boolean;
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

export function useQuery<TData, TKey = void, TError = string>(
  queryDef: QueryDef<TData, TKey, TError>,
  key?: TKey,
  options?: UseQueryOptions,
): UseQueryResult<TData, TError>;

export function useInfiniteQuery<TPage, TKey = void, TError = string>(
  queryDef: InfiniteQueryDef<TPage, TKey, TError>,
  key?: TKey,
  options?: UseQueryOptions,
): UseInfiniteQueryResult<TPage, TError>;

export function useMutation<TInput, TOutput = unknown, TError = string, TRollback = unknown>(
  mutationDef: MutationDef<TInput, TOutput, TError, TRollback>,
): UseMutationResult<TInput, TOutput, TError, TRollback>;

export function useQueryView<TState, TData, TError = string, TUpdate = TState>(
  stateDef: UiStateDef<TState, TUpdate>,
  select?: (state: TState) => QueryViewSnapshot<TData, TError>,
): QueryView<TData, TError>;

export function useInfiniteQueryView<TState, TPage, TError = string, TUpdate = TState>(
  stateDef: UiStateDef<TState, TUpdate>,
  select?: (state: TState) => InfiniteQueryViewSnapshot<TPage, TError>,
): InfiniteQueryView<TPage, TError>;

export function useVirtualRange(options: UseVirtualRangeOptions): UseVirtualRangeResult;
