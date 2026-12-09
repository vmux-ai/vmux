const rootId = __VMUX_ROOT_ID__;
const openAttribute = __VMUX_OPEN_ATTR__;
const root = document.getElementById(rootId);
if (!root || (openAttribute && root.getAttribute(openAttribute) !== 'true')) {
  dioxus.send(false);
} else {
  const entries = globalThis.__vmuxOutsideDismissEntries ??= new Map();
  entries.get(root.id)?.();
  let active = true;
  const cleanup = () => {
    if (!active) return;
    active = false;
    observer.disconnect();
    document.removeEventListener('pointerdown', pointerdown, true);
    document.removeEventListener('keydown', keydown, true);
    if (entries.get(root.id) === cleanup) entries.delete(root.id);
  };
  const dismiss = () => {
    if (!active) return;
    cleanup();
    dioxus.send(true);
  };
  const pointerdown = event => {
    if (event.composedPath().includes(root)) return;
    dismiss();
  };
  const keydown = event => {
    if (event.key !== 'Escape') return;
    event.preventDefault();
    event.stopPropagation();
    dismiss();
  };
  const observer = new MutationObserver(() => {
    if (root.isConnected && (!openAttribute || root.getAttribute(openAttribute) === 'true')) return;
    cleanup();
  });
  entries.set(root.id, cleanup);
  observer.observe(document, {
    childList: true,
    subtree: true,
    attributes: Boolean(openAttribute),
    attributeFilter: openAttribute ? [openAttribute] : undefined,
  });
  document.addEventListener('pointerdown', pointerdown, true);
  document.addEventListener('keydown', keydown, true);
}
