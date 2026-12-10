const fs = require('node:fs');
const vm = require('node:vm');
const assert = require('node:assert/strict');
const shim = fs.readFileSync(0, 'utf8');

function encodeFrame(requests) {
  const payload = Buffer.from(JSON.stringify(requests));
  const frame = Buffer.alloc(payload.length + 5);
  frame.writeUInt32LE(payload.length);
  payload.copy(frame, 4);
  frame[frame.length - 1] = 1;
  return frame;
}

class FakeElement {
  constructor(id, parent = null) {
    this.id = id;
    this.parentElement = parent;
    this.isConnected = true;
    this.dataset = {};
    this.attrs = new Map();
    this.handlers = new Map();
    this.opened = false;
  }
  getAttribute(name) { return this.attrs.get(name) ?? null; }
  setAttribute(name, value) { this.attrs.set(name, String(value)); }
  matches(selector) { return selector === ':popover-open' && this.opened; }
  closest(selector) {
    for (let el = this; el; el = el.parentElement) {
      if (selector === '[data-vmux-dropdown-root]' && el.attrs.has('data-vmux-dropdown-root')) {
        return el;
      }
    }
    return null;
  }
  addEventListener(name, fn) {
    const list = this.handlers.get(name) || [];
    list.push(fn);
    this.handlers.set(name, list);
  }
  removeEventListener(name, fn) {
    const list = this.handlers.get(name) || [];
    this.handlers.set(name, list.filter(item => item !== fn));
  }
  emit(name, event) {
    for (const fn of [...(this.handlers.get(name) || [])]) fn(event);
  }
}

async function run() {
  const docHandlers = new Map();
  const winHandlers = new Map();
  const observers = [];
  const messages = [];

  const searchRoot = new FakeElement('search-root');
  searchRoot.setAttribute('data-vmux-search-open', 'true');

  const dropdownRoot = new FakeElement('dropdown-root');
  dropdownRoot.setAttribute('data-vmux-dropdown-root', '');
  dropdownRoot.dataset.vmuxDropdownActivation = '2';

  const dropdownPopup = new FakeElement('dropdown-popup', dropdownRoot);
  dropdownPopup.setAttribute('popover', 'manual');

  const elements = new Map([
    ['search-root', searchRoot],
    ['dropdown-root', dropdownRoot],
    ['dropdown-popup', dropdownPopup],
  ]);

  const queuedFrames = [
    encodeFrame([
      { kind: 'watchWindowDismiss', revision: 1, epoch: 1, token: 10 },
      { kind: 'watchWindowDismiss', revision: 1, epoch: 1, token: 11 },
      { kind: 'cancelWatch', revision: 1, epoch: 1, token: 11 },
      { kind: 'watchOutsideDismiss', revision: 1, epoch: 1, token: 20, element: 'missing-root', open_attribute: 'data-vmux-search-open' },
      { kind: 'watchOutsideDismiss', revision: 1, epoch: 1, token: 21, element: 'search-root', open_attribute: 'data-vmux-search-open' },
    ]),
    encodeFrame([
      { kind: 'watchDropdownDismiss', revision: 1, epoch: 1, token: 30, element: 'dropdown-popup', activation: 2 },
    ]),
    encodeFrame([
      { kind: 'watchDropdownDismiss', revision: 1, epoch: 1, token: 31, element: 'dropdown-popup', activation: 2 },
    ]),
  ];
  let polls = 0;
  let releaseNextFrame = null;

  const add = (map, name, fn) => {
    const list = map.get(name) || [];
    list.push(fn);
    map.set(name, list);
  };
  const remove = (map, name, fn) => {
    const list = map.get(name) || [];
    map.set(name, list.filter(item => item !== fn));
  };
  const fire = (map, name, event) => {
    for (const fn of [...(map.get(name) || [])]) fn(event);
  };

  const scope = {
    document: {
      title: '',
      head: {},
      visibilityState: 'visible',
      addEventListener(name, fn) { add(docHandlers, name, fn); },
      removeEventListener(name, fn) { remove(docHandlers, name, fn); },
      querySelector: () => null,
      querySelectorAll: () => [],
      getSelection: () => ({ isCollapsed: true }),
      getElementById: id => elements.get(id) ?? null,
    },
    addEventListener(name, fn) { add(winHandlers, name, fn); },
    removeEventListener(name, fn) { remove(winHandlers, name, fn); },
    TextEncoder, TextDecoder, Uint8Array, DataView, ArrayBuffer,
    Map, Set, WeakMap, WeakSet, Promise,
    Element: FakeElement,
    HTMLInputElement: class {},
    HTMLTextAreaElement: class {},
    XMLHttpRequest: class { open() {} send() {} },
    MutationObserver: class {
      constructor(cb) { this.cb = cb; this.disconnected = false; observers.push(this); }
      observe() {}
      disconnect() { this.disconnected = true; }
    },
    ResizeObserver: class { observe() {} unobserve() {} disconnect() {} },
    queueMicrotask,
    requestAnimationFrame: cb => queueMicrotask(cb),
    setTimeout: cb => queueMicrotask(cb),
    clearTimeout() {},
    matchMedia: () => ({ matches: false }),
    getComputedStyle: () => ({ opacity: '1', scrollPaddingTop: '0' }),
    btoa: value => Buffer.from(value, 'binary').toString('base64'),
    atob: value => Buffer.from(value, 'base64').toString('binary'),
    ipc: { postMessage: message => messages.push(message) },
    __vmuxFrameCapability: '777',
    interpreter: { root: {}, sendSerializedEvent() {}, run_from_bytes() {} },
    fetch: async () => {
      polls += 1;
      if (polls === 1) {
        return {
          status: 412,
          ok: false,
          headers: { get: name => ({ 'x-vmux-navigation': '1', 'x-vmux-frame-epoch': '1', 'x-vmux-frame-capability': '777', 'x-vmux-frame': '0' })[name] || null },
          arrayBuffer: async () => new ArrayBuffer(0),
        };
      }
      if (polls === 2) {
        const frame = queuedFrames[0];
        return {
          status: 200,
          ok: true,
          headers: { get: name => ({ 'x-vmux-navigation': '1', 'x-vmux-frame-epoch': '1', 'x-vmux-frame-capability': '777', 'x-vmux-frame': '1' })[name] || null },
          arrayBuffer: async () => frame.buffer.slice(frame.byteOffset, frame.byteOffset + frame.byteLength),
        };
      }
      if (polls === 3 || polls === 4) {
        const frameIdx = polls - 2;
        await new Promise(resolve => { releaseNextFrame = resolve; });
        releaseNextFrame = null;
        const frame = queuedFrames[frameIdx];
        return {
          status: 200,
          ok: true,
          headers: { get: name => ({ 'x-vmux-navigation': '1', 'x-vmux-frame-epoch': '1', 'x-vmux-frame-capability': '777', 'x-vmux-frame': String(polls - 1) })[name] || null },
          arrayBuffer: async () => frame.buffer.slice(frame.byteOffset, frame.byteOffset + frame.byteLength),
        };
      }
      return new Promise(() => {});
    },
  };
  scope.window = scope;
  scope.globalThis = scope;
  vm.runInNewContext(shim, scope);
  scope.vmuxWry.start();
  const waitFrame = async () => {
    for (let i = 0; i < 20 && !releaseNextFrame; i++) {
      await new Promise(resolve => setImmediate(resolve));
    }
    assert.ok(releaseNextFrame, 'frame must advance');
  };
  await waitFrame();

  const measured = () => messages.filter(m => m.includes(':measured:'));
  assert.ok(measured().some(m => m.endsWith(':measured:20:0,0,0,0')), 'missing root resolves false immediately');

  const browserWindow = vm.runInNewContext('window', scope);
  fire(winHandlers, 'blur', { target: {} });
  assert.ok(!measured().some(m => m.includes(':measured:10:')), 'focus move inside page must not dismiss');
  fire(winHandlers, 'blur', { target: browserWindow });
  assert.ok(measured().some(m => m.endsWith(':measured:10:1,0,0,0')), 'window blur must dismiss active watch');
  assert.ok(!measured().some(m => m.includes(':measured:11:')), 'canceled watch must not fire');

  fire(docHandlers, 'pointerdown', { composedPath: () => [searchRoot] });
  assert.ok(!measured().some(m => m.includes(':measured:21:')), 'click inside root must not dismiss');
  fire(docHandlers, 'pointerdown', { composedPath: () => [dropdownRoot] });
  assert.ok(measured().some(m => m.endsWith(':measured:21:1,0,0,0')), 'outside pointerdown must dismiss');

  const advanceFrame = async () => {
    const release = releaseNextFrame;
    releaseNextFrame = null;
    release();
    await waitFrame();
  };

  await advanceFrame();
  dropdownPopup.emit('beforetoggle', { newState: 'open' });
  assert.ok(!measured().some(m => m.includes(':measured:30:')), 'opening popover keeps dropdown active');
  dropdownPopup.emit('beforetoggle', { newState: 'closed' });
  assert.ok(measured().some(m => m.endsWith(':measured:30:1,0,0,0')), 'closing open popover dismisses dropdown');

  const releaseLast = releaseNextFrame;
  releaseNextFrame = null;
  releaseLast();
  for (let i = 0; i < 20 && polls < 5; i++) {
    await new Promise(resolve => setImmediate(resolve));
  }
  dropdownRoot.dataset.vmuxDropdownActivation = '3';
  dropdownPopup.emit('beforetoggle', { newState: 'open' });
  dropdownPopup.emit('beforetoggle', { newState: 'closed' });
  assert.ok(measured().some(m => m.endsWith(':measured:31:0,0,0,0')), 'stale activation resolves false');
}

run().catch(error => {
  console.error(error);
  process.exitCode = 1;
});
