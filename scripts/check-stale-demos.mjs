import crypto from "node:crypto";
import fs from "node:fs";
import path from "node:path";

const args = process.argv.slice(2);
const strict = args.includes("--strict");
const positional = args.filter((arg) => !arg.startsWith("--"));
const rootDir = path.resolve(positional[0] || ".");
const scenariosPath = path.join(rootDir, "website/demo-scenarios.ron");
const demosRonPath = path.join(rootDir, "website/demos.ron");

function extractWatchPaths(raw) {
  const match = raw.match(/watch_paths:\s*\[([\s\S]*?)\]/);
  if (!match) return [];
  return Array.from(match[1].matchAll(/"([^"]+)"/g)).map((m) => m[1]);
}

function collectFiles(target, out) {
  if (!fs.existsSync(target)) return;
  const stat = fs.statSync(target);
  if (stat.isFile()) {
    out.push(target);
  } else if (stat.isDirectory()) {
    for (const name of fs.readdirSync(target).sort()) {
      collectFiles(path.join(target, name), out);
    }
  }
}

function hashWatchedPaths(watchPaths) {
  const files = [];
  for (const rel of watchPaths) {
    collectFiles(path.join(rootDir, rel), files);
  }
  const unique = Array.from(new Set(files)).sort();
  const h = crypto.createHash("sha256");
  for (const file of unique) {
    const rel = path.relative(rootDir, file).split(path.sep).join("/");
    h.update(rel);
    h.update(Buffer.from([0]));
    h.update(fs.readFileSync(file));
    h.update(Buffer.from([0]));
  }
  return h.digest("hex").slice(0, 16);
}

function parseDemosFingerprints(raw) {
  const out = new Map();
  let currentSlug = null;
  for (const line of raw.split(/\r?\n/)) {
    const trimmed = line.trim();
    const slugMatch = trimmed.match(/^slug:\s*"([^"]+)",$/);
    if (slugMatch) {
      currentSlug = slugMatch[1];
      if (!out.has(currentSlug)) out.set(currentSlug, null);
      continue;
    }
    const fpMatch = trimmed.match(/^ui_fingerprint:\s*Some\("([^"]+)"\),$/);
    if (fpMatch && currentSlug) {
      out.set(currentSlug, fpMatch[1]);
    }
  }
  return out;
}

const scenariosRaw = fs.readFileSync(scenariosPath, "utf8");
const demosRaw = fs.readFileSync(demosRonPath, "utf8");
const watchPaths = extractWatchPaths(scenariosRaw);
const uiHash = hashWatchedPaths(watchPaths);
const recorded = parseDemosFingerprints(demosRaw);

const stale = [];
const fresh = [];
const expectedPrefix = `${uiHash}:`;
for (const [slug, fp] of recorded.entries()) {
  if (!fp) {
    stale.push({ slug, fp: null, reason: "missing ui_fingerprint" });
  } else if (!fp.startsWith(expectedPrefix)) {
    stale.push({ slug, fp, reason: "UI hash drift" });
  } else {
    fresh.push({ slug, fp });
  }
}

console.log(
  `Demo freshness audit: ui_hash=${uiHash} (${watchPaths.length} watched paths), fresh=${fresh.length}, stale=${stale.length}`
);
if (stale.length > 0) {
  for (const item of stale) {
    console.log(
      `  [stale] ${item.slug} (${item.reason}: recorded=${item.fp ?? "none"}, expected_ui=${uiHash})`
    );
  }
  console.log("Run `vmux dx demo --only-stale` on macOS to re-record outdated demos.");
}

if (process.env.GITHUB_STEP_SUMMARY) {
  const lines = [
    "### Demo Freshness Audit",
    "",
    `- Current UI fingerprint: \`${uiHash}\` (${watchPaths.length} watched paths)`,
    `- Fresh: **${fresh.length}** · Stale: **${stale.length}**`,
    "",
  ];
  if (stale.length > 0) {
    lines.push("| Demo | Reason | Recorded |");
    lines.push("| --- | --- | --- |");
    for (const item of stale) {
      lines.push(`| \`${item.slug}\` | ${item.reason} | \`${item.fp ?? "(none)"}\` |`);
    }
    lines.push("");
    lines.push("Re-record outdated demos on macOS with:");
    lines.push("```bash");
    lines.push("vmux dx demo --only-stale");
    lines.push("```");
  }
  fs.appendFileSync(process.env.GITHUB_STEP_SUMMARY, `${lines.join("\n")}\n`);
}

if (strict && stale.length > 0) {
  process.exit(1);
}
