export const PAGE_READY_EVENT_ID: "page_ready@1";

export type UiStateEnvelope<TState = unknown, TUpdate = TState> =
  | {
      id: string;
      version: number;
      kind: "snapshot";
      payload: TState;
    }
  | {
      id: string;
      version: number;
      kind: "updates";
      payload: TUpdate[];
    };

export interface UiStateDef<TState, TUpdate = TState> {
  readonly id: string;
  readonly initial: TState;
  readonly apply: (previous: TState, updates: TUpdate[]) => TState;
}

export interface UiEventDef<TPayload = Record<string, never>> {
  readonly id: string;
}

export interface VmuxTransport {
  readonly name: string;
  ready(): Promise<void>;
  send(id: string, payload: unknown): Promise<void>;
  subscribe(id: string, onEnvelope: (envelope: UiStateEnvelope) => void): () => void;
  dispose(): void;
}

export interface HttpTransportOptions {
  baseUrl?: string;
  token?: string;
  pollIntervalMs?: number;
  fetch?: typeof globalThis.fetch;
}

export interface VmuxClientOptions extends HttpTransportOptions {
  transport?: VmuxTransport;
}

export interface MemoryTransport extends VmuxTransport {
  readonly sent: Array<{ id: string; payload: unknown }>;
  readonly readyCount: number;
  pushSnapshot<TState>(id: string, payload: TState, version?: number): void;
  pushUpdates<TUpdate>(id: string, updates: TUpdate[], version?: number): void;
}

export interface VmuxClient {
  readonly transportName: string;
  ready(): Promise<void>;
  send<TPayload>(eventDef: UiEventDef<TPayload> | string, payload?: TPayload): Promise<void>;
  getSnapshot<TState, TUpdate = TState>(stateDef: UiStateDef<TState, TUpdate>): TState;
  subscribe<TState, TUpdate = TState>(
    stateDef: UiStateDef<TState, TUpdate>,
    listener: (state: TState) => void,
  ): () => void;
  dispose(): void;
}

export function defineUiState<TState, TUpdate = TState>(spec: {
  id: string;
  initial: TState;
  apply?: (previous: TState, updates: TUpdate[]) => TState;
}): UiStateDef<TState, TUpdate>;

export function defineUiEvent<TPayload = Record<string, never>>(spec: {
  id: string;
}): UiEventDef<TPayload>;

export interface QueryDef<TData, TKey = void, TError = string> {
  readonly id: string;
  readonly state: UiStateDef<QueryViewSnapshot<TData, TError>>;
  readonly fetchEvent: UiEventDef<{ key: TKey; force?: boolean }>;
  readonly invalidateEvent: UiEventDef<{ key: TKey }>;
  readonly cancelEvent: UiEventDef<{ key: TKey }>;
}

export interface InfiniteQueryDef<TPage, TKey = void, TError = string> {
  readonly id: string;
  readonly state: UiStateDef<InfiniteQueryViewSnapshot<TPage, TError>>;
  readonly fetchEvent: UiEventDef<{ key: TKey; force?: boolean }>;
  readonly nextPageEvent: UiEventDef<{ key: TKey }>;
  readonly prevPageEvent: UiEventDef<{ key: TKey }>;
  readonly invalidateEvent: UiEventDef<{ key: TKey }>;
}

export type MutationStatus = "idle" | "pending" | "running" | "succeeded" | "failed";

export interface MutationStateSnapshot<TOutput, TError = string> {
  status?: MutationStatus;
  data?: TOutput | null;
  error?: TError | null;
}

export interface MutationDef<TInput, TOutput = unknown, TError = string, TRollback = unknown> {
  readonly id: string;
  readonly state: UiStateDef<MutationStateSnapshot<TOutput, TError>>;
  readonly triggerEvent: UiEventDef<{
    input: TInput;
    rollback?: TRollback;
    invalidateTags?: string[];
  }>;
}

export function defineQuery<TData, TKey = void, TError = string>(spec: {
  id: string;
  initial?: TData | null;
  stateId?: string;
  fetchId?: string;
  invalidateId?: string;
  cancelId?: string;
}): QueryDef<TData, TKey, TError>;

export function defineInfiniteQuery<TPage, TKey = void, TError = string>(spec: {
  id: string;
  stateId?: string;
  fetchId?: string;
  nextId?: string;
  prevId?: string;
  invalidateId?: string;
}): InfiniteQueryDef<TPage, TKey, TError>;

export function defineMutation<
  TInput,
  TOutput = unknown,
  TError = string,
  TRollback = unknown,
>(spec: {
  id: string;
  stateId?: string;
  triggerId?: string;
}): MutationDef<TInput, TOutput, TError, TRollback>;

export function vmuxBridgeTransport(bridge?: {
  emit: (id: string, payload: unknown) => unknown;
  listen: (id: string, cb: (raw: unknown) => void) => (() => void) | void;
}): VmuxTransport;

export function cefTransport(cef?: {
  emit: (message: unknown) => void;
  listen: (id: string, cb: (raw: unknown) => void) => void;
}): VmuxTransport;

export function httpTransport(
  options?: HttpTransportOptions,
): VmuxTransport & { pollNow(): Promise<void> };

export function memoryTransport(): MemoryTransport;

export function detectTransport(options?: VmuxClientOptions): VmuxTransport;

export function createVmuxClient(options?: VmuxClientOptions): VmuxClient;

export type QueryViewStatus = "idle" | "pending" | "refreshing" | "ready" | "error";

export interface QueryViewSnapshot<TData, TError = string> {
  status?: QueryViewStatus;
  data?: TData | null;
  error?: TError | null;
  revision?: number;
}

export interface QueryView<TData, TError = string> {
  readonly status: QueryViewStatus;
  readonly data: TData | null;
  readonly error: TError | null;
  readonly revision: number;
  readonly isLoading: boolean;
  readonly isRefreshing: boolean;
  readonly isReady: boolean;
  readonly isError: boolean;
  readonly hasData: boolean;
}

export interface InfiniteQueryViewSnapshot<TPage, TError = string> {
  status?: QueryViewStatus;
  pages?: TPage[];
  hasNext?: boolean;
  has_next?: boolean;
  hasPrev?: boolean;
  has_prev?: boolean;
  error?: TError | null;
  revision?: number;
}

export interface InfiniteQueryView<TPage, TError = string> {
  readonly status: QueryViewStatus;
  readonly pages: readonly TPage[];
  readonly hasNext: boolean;
  readonly hasPrev: boolean;
  readonly error: TError | null;
  readonly revision: number;
  readonly isLoading: boolean;
  readonly isLoadingMore: boolean;
  readonly isReady: boolean;
  readonly isError: boolean;
  readonly pageCount: number;
}

export interface VirtualRangeOptions {
  itemCount: number;
  itemHeight: number;
  scrollTop: number;
  viewportHeight: number;
  overscan?: number;
  measuredHeights?: Array<number | null | undefined>;
}

export interface VirtualRange {
  start: number;
  end: number;
  totalHeight: number;
  offsetTop: number;
}

export function createQueryView<TData, TError = string>(
  snapshot?: QueryViewSnapshot<TData, TError>,
): QueryView<TData, TError>;

export function createInfiniteQueryView<TPage, TError = string>(
  snapshot?: InfiniteQueryViewSnapshot<TPage, TError>,
): InfiniteQueryView<TPage, TError>;

export function paginationWindow(
  currentPage: number,
  totalPages: number,
  siblingCount?: number,
): Array<number | null>;

export function computeVirtualRange(options: VirtualRangeOptions): VirtualRange;
