const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const test = require("node:test");
const vm = require("node:vm");

const patch = fs.readFileSync(path.join(__dirname, "../src/host/shim.js"), "utf8")
  .replaceAll("__VMUX_BRIDGE_CHANNEL__", JSON.stringify("bridge"))
  .replaceAll("__VMUX_KEEPALIVE_CHANNEL__", JSON.stringify("keepalive"));

class Popup {
  constructor({ hosted, id = 1000000001, popupId = 1000000001, bridge = true, reject = false }) {
    this.calls = [];
    this.emitted = [];
    this.nativeCloses = 0;
    const context = {
      URL,
      chrome: { runtime: { getURL: (file) => `chrome-extension://extension/${file}` }, windows: {} },
      __vmuxHostedPopup: hosted,
      __vmuxPopupWindowId: popupId,
      __vmuxExtensionRuntime: {
        request: (namespace, method, args) => {
          this.calls.push([namespace, method, args]);
          if (reject) return Promise.reject(new Error("unavailable"));
          return Promise.resolve(method === "getCurrent" ? { id } : undefined);
        },
      },
      nativeClose: () => { this.nativeCloses += 1; },
    };
    if (bridge) context.cef = { emit: (event) => this.emitted.push(event) };
    this.context = vm.createContext(context);
    vm.runInContext("window = globalThis; close = nativeClose;", this.context);
    vm.runInContext(patch, this.context);
  }

  async close() {
    this.context.close();
    await new Promise(setImmediate);
  }
}

test("hosted popup closes through its owning entity even with a browser window ID", async () => {
  const popup = new Popup({ hosted: true, id: 1 });
  await popup.close();
  assert.equal(popup.calls.length, 0);
  assert.equal(popup.nativeCloses, 0);
  assert.equal(popup.emitted.length, 1);
  assert.equal(popup.emitted[0].channel, "vmux-extension-popup-close");
  assert.equal(popup.emitted[0].window_id, 1000000001);
});

test("standalone extension window retains window API close", async () => {
  const popup = new Popup({ hosted: false });
  await popup.close();
  assert.deepEqual(popup.calls.map((call) => call[1]), ["getCurrent", "remove"]);
  assert.equal(popup.calls[1][2][0], 1000000001);
  assert.equal(popup.emitted.length, 0);
});

test("ordinary browser window cannot be closed by an extension page", async () => {
  const popup = new Popup({ hosted: false, id: 1 });
  await popup.close();
  assert.deepEqual(popup.calls.map((call) => call[1]), ["getCurrent"]);
  assert.equal(popup.nativeCloses, 0);
  assert.equal(popup.emitted.length, 0);
});

test("missing host bridge retains native close fallback", async () => {
  const popup = new Popup({ hosted: true, bridge: false, reject: true });
  await popup.close();
  assert.equal(popup.nativeCloses, 1);
  assert.equal(popup.emitted.length, 0);
});

test("chrome.tabs.create routes through tabs bridge instead of windows.create", async () => {
  const calls = [];
  let nativeCreated = 0;
  const context = {
    URL,
    chrome: {
      runtime: { getURL: (file) => `chrome-extension://extension/${file}` },
      windows: {},
      tabs: {
        create: () => { nativeCreated += 1; },
      },
    },
    __vmuxExtensionRuntime: {
      request: (namespace, method, args) => {
        calls.push([namespace, method, args]);
        return Promise.resolve(null);
      },
    },
  };
  vm.createContext(context);
  vm.runInContext(patch, context);

  const tab = await context.chrome.tabs.create({ url: "options.html" });
  assert.equal(tab.active, true);
  assert.deepEqual(JSON.parse(JSON.stringify(calls)), [["tabs", "create", [{ url: "options.html" }]]]);
  assert.equal(nativeCreated, 0);
});

test("chrome.tabs.create falls back on bridge_unavailable and propagates real errors", async () => {
  let nativeUrls = [];
  const makeContext = (error) => {
    const context = {
      URL,
      chrome: {
        runtime: { getURL: (file) => `chrome-extension://extension/${file}` },
        windows: {},
        tabs: {
          create: (info) => {
            nativeUrls.push(info.url);
            return Promise.resolve();
          },
        },
      },
      __vmuxExtensionRuntime: {
        request: () => Promise.reject(error),
      },
    };
    vm.createContext(context);
    vm.runInContext(patch, context);
    return context;
  };

  const unavailable = makeContext({ code: "bridge_unavailable" });
  await unavailable.chrome.tabs.create({ url: "https://example.com/" });
  assert.deepEqual(nativeUrls, ["https://example.com/"]);

  const invalid = makeContext({ code: "invalid_url", message: "bad url" });
  await assert.rejects(
    () => invalid.chrome.tabs.create({ url: "javascript:alert(1)" }),
    (error) => error && error.code === "invalid_url",
  );
});

test("add_to_vmux.js updates installed state on SPA reinjection without rotating live nonce", () => {
  const raw = fs.readFileSync(path.join(__dirname, "../src/host/add_to_vmux.js"), "utf8");
  const render = (installed, nonce) =>
    raw
      .replaceAll("__VMUX_WEBSTORE_INSTALLED__", JSON.stringify(installed))
      .replaceAll("__VMUX_WEBSTORE_NONCE__", JSON.stringify(nonce));
  const idA = "a".repeat(32);
  const idB = "b".repeat(32);
  const emitted = [];
  const listeners = {};
  const button = {
    offsetParent: {},
    dataset: {},
    textContent: "Add to Chrome",
    closest: (sel) => (sel === "[data-vmux]" && button.dataset.vmux ? button : null),
  };
  const context = {
    location: { pathname: `/detail/first/${idA}` },
    document: {
      documentElement: {},
      querySelectorAll: (sel) => (sel.includes("button") ? [button] : []),
      createTreeWalker: () => ({ nextNode: () => null }),
      addEventListener: (name, fn) => { listeners[name] = fn; },
    },
    NodeFilter: { SHOW_TEXT: 4 },
    getComputedStyle: () => ({ backgroundColor: "rgb(26, 115, 232)" }),
    requestAnimationFrame: (fn) => fn(),
    addEventListener: () => {},
    MutationObserver: class { observe() {} },
    cef: { emit: (event) => emitted.push(event) },
  };
  context.window = context;
  vm.createContext(context);

  vm.runInContext(render([], "nonce-1"), context);
  assert.equal(button.dataset.vmux, idA);
  assert.equal(button.textContent, "Add to Vmux");

  context.location.pathname = `/detail/second/${idB}`;
  vm.runInContext(render([idB], "nonce-should-not-overwrite"), context);
  assert.equal(button.dataset.vmux, idB);
  assert.equal(button.textContent, "Manage in Vmux");

  listeners.click({
    target: button,
    preventDefault() {},
    stopImmediatePropagation() {},
  });
  assert.deepEqual(JSON.parse(JSON.stringify(emitted)), [
    { channel: "vmux-manage-extension", id: idB, nonce: "nonce-1" },
  ]);
});
