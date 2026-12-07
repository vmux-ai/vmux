#!/usr/bin/env bash
set -euo pipefail

if [ "$#" -lt 2 ]; then
  echo "Usage: $0 <slug> <input-video> [r2-bucket]" >&2
  echo "Example: $0 make-a-pr /tmp/make-a-pr-raw.mp4 vmux-media" >&2
  exit 1
fi

SLUG="$1"
INPUT="$2"
BUCKET="${3:-vmux-media}"
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
OUT_DIR="$(mktemp -d)"
trap 'rm -rf "$OUT_DIR"' EXIT

if [ "${VMUX_SKIP_DEMO_QA:-0}" != "1" ]; then
  python3 "${SCRIPT_DIR}/verify-demo-video.py" "$INPUT"
fi

MP4_TMP="$OUT_DIR/${SLUG}.mp4"
WEBP_TMP="$OUT_DIR/${SLUG}.webp"

ffmpeg -y -i "$INPUT" \
  -vf "scale='min(1440,iw)':-2:flags=lanczos" \
  -c:v libx264 -pix_fmt yuv420p -crf 23 -preset slow \
  -g 15 -keyint_min 15 -sc_threshold 0 \
  -movflags +faststart -an \
  "$MP4_TMP"

ffmpeg -y -ss 0.5 -i "$MP4_TMP" \
  -vframes 1 -c:v libwebp -quality 82 \
  "$WEBP_TMP"

MP4_SHA="$(shasum -a 256 "$MP4_TMP" | awk '{print $1}')"
WEBP_SHA="$(shasum -a 256 "$WEBP_TMP" | awk '{print $1}')"
MP4_KEY="demos/${SLUG}-${MP4_SHA:0:8}.mp4"
WEBP_KEY="demos/${SLUG}-${WEBP_SHA:0:8}.webp"

wrangler r2 object put "${BUCKET}/${MP4_KEY}" \
  --file "$MP4_TMP" \
  --content-type "video/mp4" \
  --cache-control "public, max-age=31536000, immutable"

wrangler r2 object put "${BUCKET}/${WEBP_KEY}" \
  --file "$WEBP_TMP" \
  --content-type "image/webp" \
  --cache-control "public, max-age=31536000, immutable"

echo "Published:"
echo "  r2_key: Some(\"${MP4_KEY}\"),"
echo "  poster_r2_key: Some(\"${WEBP_KEY}\"),"
echo "  sha256: Some(\"${MP4_SHA}\"),"
