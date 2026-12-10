import {
  PAGE_READY_EVENT_ID,
  computeDropPlacement,
  computeSplitSizes,
  computeVirtualRange,
  createVmuxClient,
  defineUiEvent,
  defineUiState,
  filterAndSortRows,
  highlightMatches,
  memoryTransport,
  paginationWindow,
  type DropPlacement,
  type HighlightSegment,
  type SplitSizes,
  type VirtualRange,
} from "../src/index.js";
import {
  VmuxProvider,
  useSendUiEvent,
  useUiState,
  useVirtualRange,
  useVmuxClient,
} from "../src/react.js";

const readyId: "page_ready@1" = PAGE_READY_EVENT_ID;

const CounterState = defineUiState<{ count: number; items: string[] }>({
  id: "counter@1",
  initial: { count: 0, items: [] },
});

const BumpEvent = defineUiEvent<{ delta: number }>({ id: "bump@1" });

const transport = memoryTransport();
const client = createVmuxClient({ transport });
const snapshot: { count: number; items: string[] } = client.getSnapshot(CounterState);
const sendPromise: Promise<void> = client.send(BumpEvent, { delta: 1 });

const slots: Array<number | null> = paginationWindow(3, 12, 1);
const range: VirtualRange = computeVirtualRange({
  itemCount: 100,
  itemHeight: 40,
  scrollTop: 0,
  viewportHeight: 320,
});
const rows: number[] = filterAndSortRows(
  [{ id: "name" }],
  [{ cells: ["alpha"] }],
  { filter: "a", sort: { columnId: "name", direction: "ascending" } },
);
const split: SplitSizes = computeSplitSizes(0.5, 0.1, { minRatio: 0.2, maxRatio: 0.8 });
const placement: DropPlacement = computeDropPlacement(10, 40, { allowInside: true });
const segments: HighlightSegment[] = highlightMatches("Vmux Framework", "vmux");

export function TypeCheckHarness() {
  const activeClient = useVmuxClient();
  const state = useUiState(CounterState);
  const sendBump = useSendUiEvent(BumpEvent);
  const virtual = useVirtualRange({ itemCount: state.items.length, itemHeight: 32 });
  void readyId;
  void snapshot;
  void sendPromise;
  void slots;
  void range;
  void rows;
  void split;
  void placement;
  void segments;
  void activeClient;
  void sendBump({ delta: 1 });
  void virtual.onScroll;
  return VmuxProvider({ client, children: null });
}
