#!/usr/bin/env bash
set -euo pipefail

MANIFEST="${1:-website/demos.ron}"
python3 - "$MANIFEST" <<'PY'
import concurrent.futures, pathlib, re, subprocess, sys

text = pathlib.Path(sys.argv[1]).read_text()
base_match = re.search(r'media_base_url:\s*"([^"]+)"', text)
if not base_match:
    sys.exit(f"missing media_base_url in {sys.argv[1]}")
base = base_match.group(1).rstrip("/")

assets = []
seen = set()
for line in text.splitlines():
    s = line.strip()
    if s.startswith("r2_key:"):
        m = re.search(r'"([^"]+)"', s)
        if m and m.group(1).lstrip("/") not in seen:
            key = m.group(1).lstrip("/")
            seen.add(key)
            assets.append((key, "video/mp4"))
    elif s.startswith("poster_r2_key:"):
        m = re.search(r'"([^"]+)"', s)
        if m and m.group(1).lstrip("/") not in seen:
            key = m.group(1).lstrip("/")
            seen.add(key)
            assets.append((key, "image/jpeg"))

if not assets:
    sys.exit(f"no r2_key/poster_r2_key entries found in {sys.argv[1]}")

def check(item):
    key, ctype = item
    url = f"{base}/{key}"
    cmd = ["curl", "-sS", "--max-time", "15", "-o", "/dev/null", "-w", "%{http_code} %{content_type}"]
    if ctype == "video/mp4":
        cmd.extend(["-r", "0-1023"])
    else:
        cmd.append("-I")
    cmd.append(url)
    res = subprocess.run(cmd, capture_output=True, text=True)
    out = res.stdout.strip()
    if res.returncode != 0 or not (out.startswith("200 ") or out.startswith("206 ")) or ctype not in out:
        return f"{key}: {out or res.stderr.strip()}"
    return None

with concurrent.futures.ThreadPoolExecutor(max_workers=8) as pool:
    errors = [e for e in pool.map(check, assets) if e]

if errors:
    print("R2 demo media verification failed:", file=sys.stderr)
    for err in errors:
        print(f"  - {err}", file=sys.stderr)
    sys.exit(1)

print(f"Verified {len(assets)} R2 demo media asset(s) live at {base}")
PY
