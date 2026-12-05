const fs = require('node:fs');
const vm = require('node:vm');
const assert = require('node:assert/strict');
const template = fs.readFileSync(0, 'utf8');

function instantiate(rootId, openAttr) {
  return template
    .replace('__VMUX_ROOT_ID__', JSON.stringify(rootId))
    .replace('__VMUX_OPEN_ATTR__', JSON.stringify(openAttr));
}

function harness(rootExists) {
  const listeners = new Map();
  const sent = [];
  let observerCallback = null;
  let disconnected = false;
  const root = rootExists
    ? {
        id: 'search-root',
        isConnected: true,
        openValue: 'true',
        getAttribute(name) {
          return name === 'data-vmux-search-open' ? this.openValue : null;
        },
      }
    : null;
  const scope = {
    Map,
    Boolean,
    dioxus: { send(value) { sent.push(value); } },
    MutationObserver: class {
      constructor(callback) { observerCallback = callback; }
      observe() {}
      disconnect() { disconnected = true; }
    },
    document: {
      getElementById(id) { return root && root.id === id ? root : null; },
      addEventListener(name, handler) { listeners.set(name, handler); },
      removeEventListener(name, handler) {
        if (listeners.get(name) === handler) listeners.delete(name);
      },
    },
  };
  scope.globalThis = scope;
  vm.runInNewContext(instantiate('search-root', 'data-vmux-search-open'), scope);
  return {
    root,
    listeners,
    sent,
    triggerMutation() { observerCallback?.(); },
    isDisconnected() { return disconnected; },
  };
}

{
  const missing = harness(false);
  assert.deepEqual(missing.sent, [false]);
  assert.equal(missing.listeners.size, 0);
}

{
  const outside = harness(true);
  outside.listeners.get('pointerdown')({ composedPath: () => [outside.root] });
  assert.deepEqual(outside.sent, [], 'pointer inside root must not dismiss');
  outside.listeners.get('pointerdown')({ composedPath: () => [{}] });
  assert.deepEqual(outside.sent, [true]);
  assert.equal(outside.listeners.size, 0);
  assert.equal(outside.isDisconnected(), true);
}

{
  const escape = harness(true);
  let prevented = false;
  let stopped = false;
  escape.listeners.get('keydown')({
    key: 'Enter',
    preventDefault() { prevented = true; },
    stopPropagation() { stopped = true; },
  });
  assert.deepEqual(escape.sent, []);
  escape.listeners.get('keydown')({
    key: 'Escape',
    preventDefault() { prevented = true; },
    stopPropagation() { stopped = true; },
  });
  assert.equal(prevented, true);
  assert.equal(stopped, true);
  assert.deepEqual(escape.sent, [true]);
  assert.equal(escape.listeners.size, 0);
}

{
  const closed = harness(true);
  closed.root.openValue = 'false';
  closed.triggerMutation();
  assert.deepEqual(closed.sent, [], 'attribute close cleans up without emitting dismiss');
  assert.equal(closed.listeners.size, 0);
  assert.equal(closed.isDisconnected(), true);
}
