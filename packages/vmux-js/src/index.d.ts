export const PAGE_READY_EVENT_ID: "page_ready@1";

export type UiStateEnvelope<TState = unknown, TUpdate = Partial<TState>> =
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

export interface UiStateDef<TState, TUpdate = Partial<TState>> {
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
  waitMs?: number;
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
  getSnapshot<TState, TUpdate = Partial<TState>>(stateDef: UiStateDef<TState, TUpdate>): TState;
  subscribe<TState, TUpdate = Partial<TState>>(
    stateDef: UiStateDef<TState, TUpdate>,
    listener: (state: TState) => void,
  ): () => void;
  dispose(): void;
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

export function defineUiState<TState, TUpdate = Partial<TState>>(spec: {
  id: string;
  initial: TState;
  apply?: (previous: TState, updates: TUpdate[]) => TState;
}): UiStateDef<TState, TUpdate>;

export function defineUiEvent<TPayload = Record<string, never>>(spec: {
  id: string;
}): UiEventDef<TPayload>;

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

export function paginationWindow(
  currentPage: number,
  totalPages: number,
  siblingCount?: number,
): Array<number | null>;

export function computeVirtualRange(options: VirtualRangeOptions): VirtualRange;

export type SortDirection = "ascending" | "descending";

export interface TableSortSpec {
  columnId: string;
  direction: SortDirection;
}

export interface TableColumnSpec {
  id: string;
}

export interface TableRowSpec {
  cells: readonly unknown[];
}

export function filterAndSortRows(
  columns: readonly TableColumnSpec[],
  rows: readonly TableRowSpec[],
  options?: { filter?: string; sort?: TableSortSpec | null },
): number[];

export interface SplitSizes {
  primary: number;
  secondary: number;
}

export function computeSplitSizes(
  ratio: number,
  deltaRatio?: number,
  options?: { minRatio?: number; maxRatio?: number },
): SplitSizes;

export type DropPlacement = "before" | "inside" | "after";

export function computeDropPlacement(
  pointerOffset: number,
  itemSize: number,
  options?: { allowInside?: boolean },
): DropPlacement;

export interface HighlightSegment {
  text: string;
  matched: boolean;
}

export function highlightMatches(text: string, query: string): HighlightSegment[];
