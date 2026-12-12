const fs = require("fs");
const assert = require("assert");
const source = fs.readFileSync(0, "utf8");

function runCase(initialRect, vw, vh) {
  let flippedUp = false;
  let flippedDown = false;
  class FakeHTMLElement {
    constructor() {
      this.style = {};
    }
    getBoundingClientRect() {
      const r = { ...initialRect };
      if (this.style.bottom === "100%") {
        flippedUp = true;
        const h = r.bottom - r.top;
        r.bottom = r.top - 8;
        r.top = r.bottom - h;
      } else if (this.style.top === "100%") {
        flippedDown = true;
        const h = r.bottom - r.top;
        r.top = r.bottom + 8;
        r.bottom = r.top + h;
      }
      return r;
    }
  }
  const el = new FakeHTMLElement();
  globalThis.HTMLElement = FakeHTMLElement;
  globalThis.window = { innerWidth: vw, innerHeight: vh };
  globalThis.document = {
    getElementById(id) {
      return id === "float-probe" ? el : null;
    },
  };
  eval(source);
  return { style: el.style, flippedUp, flippedDown };
}

const bottomOverflow = runCase({ top: 700, bottom: 860, left: 100, right: 300 }, 1000, 800);
assert.strictEqual(bottomOverflow.flippedUp, true, "should flip upward on bottom overflow");
assert.strictEqual(bottomOverflow.style.bottom, "100%");

const topOverflow = runCase({ top: -40, bottom: 80, left: 100, right: 300 }, 1000, 800);
assert.strictEqual(topOverflow.flippedDown, true, "should flip downward on top overflow");
assert.strictEqual(topOverflow.style.top, "100%");

const rightOverflow = runCase({ top: 100, bottom: 200, left: 880, right: 1040 }, 1000, 800);
assert.strictEqual(rightOverflow.style.translate, "-48px 0px", "should shift left on right edge overflow");

const leftOverflow = runCase({ top: 100, bottom: 200, left: -20, right: 180 }, 1000, 800);
assert.strictEqual(leftOverflow.style.translate, "28px 0px", "should shift right on left edge overflow");

const inBounds = runCase({ top: 100, bottom: 200, left: 100, right: 300 }, 1000, 800);
assert.strictEqual(inBounds.style.translate, undefined, "in-bounds element should not translate");
assert.strictEqual(inBounds.flippedUp, false);
assert.strictEqual(inBounds.flippedDown, false);
