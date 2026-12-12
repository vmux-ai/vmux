import http from "node:http";
import fs from "node:fs";
import path from "node:path";
import assert from "node:assert/strict";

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
  const { chromium } = await import("playwright");
  const { server, baseUrl } = await startStaticServer(distDir);
  const browser = await chromium.launch({ headless: true });

  try {
    const routes = ["/", "/ui", "/features", "/use-cases", "/framework", "/ar/ui"];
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

      if (route === "/ar/ui") {
        assert.equal(audit.dir, "rtl", "[/ar/ui] must set dir=rtl");
      }
      if (route === "/ui") {
        assert.ok(audit.sectionCount >= 65, `[/ui] expected >= 65 sections, got ${audit.sectionCount}`);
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
