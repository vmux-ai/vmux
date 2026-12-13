import http from "node:http";
import fs from "node:fs";
import path from "node:path";
import assert from "node:assert/strict";
import { createRequire } from "node:module";

function loadPlaywright() {
  const req = createRequire(import.meta.url);
  for (const base of (process.env.NODE_PATH || "").split(path.delimiter).filter(Boolean)) {
    const candidate = path.join(base, "playwright");
    if (fs.existsSync(candidate)) {
      return req(candidate);
    }
  }
  return req("playwright");
}

const distDir = path.resolve(
  process.argv[2] || "website/target/dx/vmux_website/release/web/public"
);

const MIME = {
  ".html": "text/html; charset=utf-8",
  ".js": "application/javascript; charset=utf-8",
  ".mjs": "application/javascript; charset=utf-8",
  ".css": "text/css; charset=utf-8",
  ".wasm": "application/wasm",
  ".svg": "image/svg+xml",
  ".png": "image/png",
  ".jpg": "image/jpeg",
  ".jpeg": "image/jpeg",
  ".webp": "image/webp",
  ".mp4": "video/mp4",
  ".json": "application/json; charset=utf-8",
  ".xml": "application/xml; charset=utf-8",
  ".txt": "text/plain; charset=utf-8",
  ".ico": "image/x-icon",
  ".woff2": "font/woff2",
};

function startStaticServer(rootDir) {
  return new Promise((resolve) => {
    const server = http.createServer((req, res) => {
      const cleanUrl = (req.url || "/").split("?")[0].split("#")[0];
      const safeRel = path.normalize(decodeURIComponent(cleanUrl)).replace(/^(\.\.(\/|\\|$))+/, "");
      const candidates = [
        path.join(rootDir, safeRel),
        path.join(rootDir, safeRel, "index.html"),
        path.join(rootDir, `${safeRel}.html`),
        path.join(rootDir, "index.html"),
      ];
      const filePath = candidates.find((p) => {
        try {
          return fs.statSync(p).isFile();
        } catch {
          return false;
        }
      });
      if (!filePath) {
        res.writeHead(404);
        res.end("Not found");
        return;
      }
      const ext = path.extname(filePath).toLowerCase();
      res.writeHead(200, { "Content-Type": MIME[ext] || "application/octet-stream" });
      fs.createReadStream(filePath).pipe(res);
    });
    server.listen(0, "127.0.0.1", () => {
      const addr = server.address();
      resolve({ server, baseUrl: `http://127.0.0.1:${addr.port}` });
    });
  });
}

async function main() {
  assert.ok(fs.existsSync(distDir), `SSG output directory missing: ${distDir}`);
  const { chromium } = loadPlaywright();
  const { server, baseUrl } = await startStaticServer(distDir);
  const browser = await chromium.launch({ headless: true });

  try {
    const routes = [
      "/",
      "/ui",
      "/ui/desktop",
      "/ja/ui/desktop",
      "/features",
      "/use-cases",
      "/framework",
      "/ja/features",
      "/ar/ui",
      "/ar/features",
    ];
    for (const route of routes) {
      const page = await browser.newPage({ viewport: { width: 1440, height: 900 } });
      const consoleErrors = [];
      const pageErrors = [];
      const failedLocal = [];

      page.on("console", (msg) => {
        if (msg.type() === "error") consoleErrors.push(msg.text());
      });
      page.on("pageerror", (err) => pageErrors.push(String(err)));
      page.on("response", (resp) => {
        if (resp.url().startsWith(baseUrl) && resp.status() >= 400) {
          failedLocal.push(`${resp.status()} ${resp.url()}`);
        }
      });

      await page.goto(`${baseUrl}${route}`, { waitUntil: "networkidle" });
      await page.waitForTimeout(400);

      const audit = await page.evaluate(() => {
        const imgs = Array.from(document.querySelectorAll("img"));
        const brokenImages = imgs
          .filter((img) => img.complete && img.naturalWidth === 0)
          .map((img) => img.getAttribute("src"));
        const overflowPx = document.documentElement.scrollWidth - window.innerWidth;
        const dir = document.documentElement.getAttribute("dir") || "ltr";
        const sectionCount = document.querySelectorAll("[data-ui-section]").length;
        return { brokenImages, overflowPx, dir, sectionCount };
      });

      assert.deepEqual(pageErrors, [], `[${route}] uncaught page errors: ${pageErrors.join("; ")}`);
      assert.deepEqual(consoleErrors, [], `[${route}] console errors: ${consoleErrors.join("; ")}`);
      assert.deepEqual(failedLocal, [], `[${route}] local HTTP errors: ${failedLocal.join("; ")}`);
      assert.deepEqual(audit.brokenImages, [], `[${route}] broken images: ${audit.brokenImages.join(", ")}`);
      assert.ok(audit.overflowPx <= 2, `[${route}] horizontal overflow ${audit.overflowPx}px`);

      if (route === "/ar/ui" || route === "/ar/features") {
        assert.equal(audit.dir, "rtl", `[${route}] must set dir=rtl`);
      }
      if (route === "/ui") {
        assert.ok(audit.sectionCount >= 66, `[/ui] expected >= 66 sections, got ${audit.sectionCount}`);
        const presetColors = await page.evaluate(() => {
          const ocean = document.querySelector('#preset-matrix [data-preset="ocean"] .vmux-primary-action');
          const sakura = document.querySelector('#preset-matrix [data-preset="sakura"] .vmux-primary-action');
          const def = document.querySelector('#preset-matrix [data-preset="default"] .vmux-primary-action');
          return {
            ocean: ocean ? getComputedStyle(ocean).backgroundImage : "",
            sakura: sakura ? getComputedStyle(sakura).backgroundImage : "",
            def: def ? getComputedStyle(def).backgroundImage : "",
          };
        });
        assert.notEqual(
          presetColors.ocean,
          presetColors.def,
          "[/ui#preset-matrix] Ocean Primary button must render chromatic accent, not monochrome default"
        );
        assert.notEqual(
          presetColors.sakura,
          presetColors.ocean,
          "[/ui#preset-matrix] Sakura and Ocean Primary buttons must render distinct preset accents"
        );
        await page.locator("#button button", { hasText: "Destructive" }).first().click();
        await page.waitForTimeout(100);
        await page.locator('#button [role="tab"]', { hasText: "Code" }).click();
        await page.waitForTimeout(150);
        const generatedText = await page.locator('[data-storybook-code="button"]').innerText();
        assert.ok(
          generatedText.includes("ButtonVariant::Destructive"),
          "[/ui#button] clicking Destructive must update generated RSX code live"
        );
        await page.locator('#button [role="tab"]', { hasText: "Preview" }).click();
        await page.waitForTimeout(100);

        await page.locator("#dialog button", { hasText: "Open Dialog" }).click();
        await page.locator('[role="dialog"]').first().waitFor({ state: "visible", timeout: 4000 });
        await page.keyboard.press("Escape");
        await page.waitForTimeout(250);

        await page.locator("#drawer button", { hasText: "Open Drawer" }).click();
        await page.locator('[data-slot="drawer-panel"]').waitFor({ state: "visible", timeout: 4000 });
        await page.keyboard.press("Escape");
        await page.waitForTimeout(250);

        await page.locator("#popover button", { hasText: "Toggle Popover" }).click();
        await page.locator('[data-slot="popover-content"]').waitFor({ state: "visible", timeout: 4000 });
        await page.keyboard.press("Escape");
        await page.waitForTimeout(200);

        const dateTrigger = page.locator('#date-picker button[aria-haspopup="dialog"]').first();
        await dateTrigger.click();
        await page.locator('#date-picker [data-slot="date-picker"][data-state="open"]').waitFor({ state: "visible", timeout: 4000 });
        await page.keyboard.press("Escape");
        await page.waitForTimeout(200);

        const menuCheck = page.locator('#menu-items [role="menuitemcheckbox"]').first();
        const beforeCheck = await menuCheck.getAttribute("aria-checked");
        await menuCheck.click();
        await page.waitForTimeout(150);
        const afterCheck = await menuCheck.getAttribute("aria-checked");
        assert.notEqual(beforeCheck, afterCheck, "[/ui#menu-items] MenuCheckboxItem must toggle aria-checked");

        const inactiveTab = page.locator('#tabs [role="tab"][aria-selected="false"]').first();
        if ((await inactiveTab.count()) > 0) {
          const tabLabel = (await inactiveTab.innerText()).trim();
          await inactiveTab.click();
          await page.waitForTimeout(150);
          const clickedTab = page.locator('#tabs [role="tab"]', { hasText: tabLabel }).first();
          assert.equal(
            await clickedTab.getAttribute("aria-selected"),
            "true",
            "[/ui#tabs] clicking inactive tab must select it"
          );
        }
      }
      if (route === "/ui/desktop") {
        const polarity = await page.evaluate(() => {
          const canvas = document.createElement("canvas");
          canvas.width = 1;
          canvas.height = 1;
          const ctx = canvas.getContext("2d");
          const lum = (cssColor, backdrop) => {
            ctx.clearRect(0, 0, 1, 1);
            ctx.fillStyle = backdrop;
            ctx.fillRect(0, 0, 1, 1);
            ctx.fillStyle = cssColor;
            ctx.fillRect(0, 0, 1, 1);
            const [r, g, b] = ctx.getImageData(0, 0, 1, 1).data;
            const lin = (c) => {
              const s = c / 255;
              return s <= 0.03928 ? s / 12.92 : Math.pow((s + 0.055) / 1.055, 2.4);
            };
            return 0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b);
          };
          const checkPair = (specimen, bgRole, fgRole, backdrop) => {
            const root = document.querySelector(`[data-desktop-qa-specimen="${specimen}"]`);
            const bgEl = bgRole === "self" ? root : root?.querySelector(`[data-qa-role="${bgRole}"]`);
            const fgEl = root?.querySelector(`[data-qa-role="${fgRole}"]`);
            if (!bgEl || !fgEl) return { ok: false, specimen, reason: "missing element" };
            const bgLum = lum(getComputedStyle(bgEl).backgroundColor, backdrop);
            const fgLum = lum(getComputedStyle(fgEl).backgroundColor, backdrop);
            return { ok: fgLum > bgLum, specimen, bgLum, fgLum };
          };
          return [
            checkPair("side-sheet-light", "shell", "active-row", "#e8eaf0"),
            checkPair("side-sheet-dark", "shell", "active-row", "#18191e"),
            checkPair("start-page-light", "self", "forward-card", "#f2f3f5"),
            checkPair("start-page-dark", "self", "forward-card", "#18191e"),
          ];
        });
        for (const item of polarity) {
          assert.ok(
            item.ok,
            `[/ui/desktop] polarity violated on ${item.specimen}: forward(${item.fgLum}) must be lighter than background(${item.bgLum})`
          );
        }
      }
      if (route === "/features") {
        const arLocaleBtn = page.locator('#localization button[aria-label="ar"]').first();
        if ((await arLocaleBtn.count()) > 0) {
          await arLocaleBtn.click();
          await page.waitForTimeout(150);
          await page.locator('#localization [dir="rtl"][lang="ar"]').waitFor({ state: "visible", timeout: 4000 });
        }

        const gallerySwitch = page.locator('#ui-gallery [role="switch"]').first();
        if ((await gallerySwitch.count()) > 0) {
          const beforeSwitch = await gallerySwitch.getAttribute("aria-checked");
          await gallerySwitch.click();
          await page.waitForTimeout(150);
          const afterSwitch = await gallerySwitch.getAttribute("aria-checked");
          assert.notEqual(beforeSwitch, afterSwitch, "[/features#ui-gallery] Switch must toggle aria-checked");
        }

        const allSteps = page.locator("#code-editor button[aria-pressed]");
        const stepCount = await allSteps.count();
        let targetIdx = -1;
        for (let i = 0; i < stepCount; i++) {
          if ((await allSteps.nth(i).getAttribute("aria-pressed")) === "false") {
            targetIdx = i;
            break;
          }
        }
        if (targetIdx >= 0) {
          await allSteps.nth(targetIdx).click();
          await page.waitForTimeout(150);
          assert.equal(
            await allSteps.nth(targetIdx).getAttribute("aria-pressed"),
            "true",
            "[/features#code-editor] clicking inactive step must activate it"
          );
        }
      }

      console.log(`PASS ${route} (sections=${audit.sectionCount}, overflow=${audit.overflowPx}px, dir=${audit.dir})`);
      await page.close();
    }
  } finally {
    await browser.close();
    server.close();
  }
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
