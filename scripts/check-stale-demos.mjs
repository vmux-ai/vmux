import crypto from "node:crypto";
import fs from "node:fs";
import path from "node:path";

const args = process.argv.slice(2);
const strict = args.includes("--strict");
const positional = args.filter((arg) => !arg.startsWith("--"));
const rootDir = path.resolve(positional[0] || ".");
const scenariosPath = path.join(rootDir, "website/demo-scenarios.ron");
const demosRonPath = path.join(rootDir, "website/demos.ron");

function extractStringArray(block) {
  return Array.from(block.matchAll(/"([^"]+)"/g)).map((m) => m[1]);
}

function extractDefaultWatchPaths(raw) {
  const demosIdx = raw.indexOf("demos:");
  const header = demosIdx >= 0 ? raw.slice(0, demosIdx) : raw;
  const match = header.match(/watch_paths:\s*\[([\s\S]*?)\]/);
  return match ? extractStringArray(match[1]) : [];
}

function extractDemoWatchPaths(raw) {
  const out = new Map();
  const demosIdx = raw.indexOf("demos:");
  if (demosIdx < 0) return out;
  const shotsIdx = raw.indexOf("screenshots:", demosIdx);
  const section = shotsIdx >= 0 ? raw.slice(demosIdx, shotsIdx) : raw.slice(demosIdx);
  const lines = section.split(/\r?\n/);
  let currentSlug = null;
  let collecting = false;
  let buf = "";
  for (const line of lines) {
    const trimmed = line.trim();
    const slugMatch = trimmed.match(/^slug:\s*"([^"]+)",$/);
    if (slugMatch) {
      currentSlug = slugMatch[1];
      if (!out.has(currentSlug)) out.set(currentSlug, []);
      collecting = false;
      buf = "";
      continue;
    }
    if (!currentSlug) continue;
    if (!collecting && trimmed.startsWith("watch_paths:")) {
      buf = trimmed;
      if (trimmed.includes("]")) {
        const m = buf.match(/\[([\s\S]*?)\]/);
        if (m) out.set(currentSlug, extractStringArray(m[1]));
        buf = "";
      } else {
        collecting = true;
      }
      continue;
    }
    if (collecting) {
      buf += `\n${trimmed}`;
      if (trimmed.includes("]")) {
        const m = buf.match(/\[([\s\S]*?)\]/);
        if (m) out.set(currentSlug, extractStringArray(m[1]));
        collecting = false;
        buf = "";
      }
    }
  }
  return out;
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
const defaultWatchPaths = extractDefaultWatchPaths(scenariosRaw);
const demoWatchMap = extractDemoWatchPaths(scenariosRaw);
const uiHash = hashWatchedPaths(defaultWatchPaths);
const demoUiHashes = new Map();
for (const [slug, paths] of demoWatchMap.entries()) {
  demoUiHashes.set(slug, paths.length > 0 ? hashWatchedPaths(paths) : "-");
}
const recorded = parseDemosFingerprints(demosRaw);

const stale = [];
const fresh = [];
for (const [slug, fp] of recorded.entries()) {
  const scopeHash = demoUiHashes.get(slug) ?? "-";
  const expectedPrefix = `${uiHash}:${scopeHash}:`;
  if (!fp) {
    stale.push({ slug, fp: null, expected: `${uiHash}:${scopeHash}`, reason: "missing ui_fingerprint" });
  } else if (!fp.startsWith(`${uiHash}:`)) {
    stale.push({ slug, fp, expected: `${uiHash}:${scopeHash}`, reason: "shared UI hash drift" });
  } else if (!fp.startsWith(expectedPrefix)) {
    stale.push({ slug, fp, expected: `${uiHash}:${scopeHash}`, reason: "demo crate UI hash drift" });
  } else {
    fresh.push({ slug, fp });
  }
}

console.log(
  `Demo freshness audit: ui_hash=${uiHash} (${defaultWatchPaths.length} shared paths, ${demoWatchMap.size} scoped demos), fresh=${fresh.length}, stale=${stale.length}`
);
if (stale.length > 0) {
  for (const item of stale) {
    console.log(
      `  [stale] ${item.slug} (${item.reason}: recorded=${item.fp ?? "none"}, expected_prefix=${item.expected}:*)`
    );
  }
  console.log("Run `vmux dx demo --only-stale` on macOS to re-record outdated demos.");
}

if (process.env.GITHUB_STEP_SUMMARY) {
  const lines = [
    "### Demo Freshness Audit",
    "",
    `- Shared UI fingerprint: \`${uiHash}\` (${defaultWatchPaths.length} shared paths, ${demoWatchMap.size} per-demo scopes)`,
    `- Fresh: **${fresh.length}** · Stale: **${stale.length}**`,
    "",
  ];
  if (stale.length > 0) {
    lines.push("| Demo | Reason | Recorded | Expected UI Prefix |");
    lines.push("| --- | --- | --- | --- |");
    for (const item of stale) {
      lines.push(`| \`${item.slug}\` | ${item.reason} | \`${item.fp ?? "(none)"}\` | \`${item.expected}\` |`);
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
