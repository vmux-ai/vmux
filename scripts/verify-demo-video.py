#!/usr/bin/env python3
import argparse
import shutil
import subprocess
import sys
from pathlib import Path

WIDTH = 160
HEIGHT = 90
FRAME_BYTES = WIDTH * HEIGHT
SAMPLE_FPS = 30


def extract_gray_frames(video_path: Path) -> list[bytes]:
    ffmpeg = shutil.which("ffmpeg")
    if not ffmpeg:
        raise RuntimeError("ffmpeg is required on PATH to verify demo videos")
    cmd = [
        ffmpeg,
        "-v",
        "error",
        "-i",
        str(video_path),
        "-vf",
        f"fps={SAMPLE_FPS},scale={WIDTH}:{HEIGHT}:flags=area",
        "-f",
        "rawvideo",
        "-pix_fmt",
        "gray",
        "-",
    ]
    proc = subprocess.run(cmd, capture_output=True, check=False)
    if proc.returncode != 0:
        detail = proc.stderr.decode("utf-8", errors="replace").strip()
        raise RuntimeError(f"ffmpeg decode failed ({proc.returncode}): {detail}")
    raw = proc.stdout
    count = len(raw) // FRAME_BYTES
    return [raw[i * FRAME_BYTES : (i + 1) * FRAME_BYTES] for i in range(count)]


def mean_luma(frame: bytes) -> float:
    return sum(frame) / FRAME_BYTES


def mean_abs_diff(a: bytes, b: bytes) -> float:
    return sum(abs(x - y) for x, y in zip(a, b)) / FRAME_BYTES


def extreme_fractions(frame: bytes) -> tuple[float, float]:
    white = sum(1 for px in frame if px >= 248) / FRAME_BYTES
    black = sum(1 for px in frame if px <= 8) / FRAME_BYTES
    return white, black


def detect_flashes(
    frames: list[bytes],
    max_run: int = 6,
    luma_jump: float = 18.0,
    diff_jump: float = 22.0,
    return_diff: float = 12.0,
    return_luma: float = 10.0,
) -> list[str]:
    if len(frames) < 3:
        return []
    lumas = [mean_luma(frame) for frame in frames]
    issues: list[str] = []
    i = 1
    while i < len(frames) - 1:
        matched_end = None
        for run in range(1, max_run + 1):
            end = i + run - 1
            after = end + 1
            if after >= len(frames):
                break
            before = i - 1
            if abs(lumas[before] - lumas[after]) > return_luma:
                continue
            if mean_abs_diff(frames[before], frames[after]) > return_diff:
                continue
            spike_luma = max(
                min(abs(lumas[k] - lumas[before]), abs(lumas[k] - lumas[after]))
                for k in range(i, after)
            )
            spike_diff = max(
                min(
                    mean_abs_diff(frames[k], frames[before]),
                    mean_abs_diff(frames[k], frames[after]),
                )
                for k in range(i, after)
            )
            if spike_luma >= luma_jump or spike_diff >= diff_jump:
                peak_idx = max(
                    range(i, after),
                    key=lambda k: min(
                        mean_abs_diff(frames[k], frames[before]),
                        mean_abs_diff(frames[k], frames[after]),
                    ),
                )
                white, black = extreme_fractions(frames[peak_idx])
                kind = "flash"
                if white >= 0.45 and lumas[peak_idx] > lumas[before] + luma_jump:
                    kind = "white-flash"
                elif black >= 0.45 and lumas[peak_idx] < lumas[before] - luma_jump:
                    kind = "black-flash"
                t_start = i / SAMPLE_FPS
                t_end = after / SAMPLE_FPS
                issues.append(
                    f"{kind} at {t_start:.2f}s-{t_end:.2f}s ({run} frame(s), "
                    f"luma {lumas[before]:.1f}->{lumas[peak_idx]:.1f}->{lumas[after]:.1f}, "
                    f"diff={spike_diff:.1f}, white={white:.0%}, black={black:.0%})"
                )
                matched_end = end
                break
        if matched_end is not None:
            i = matched_end + 1
        else:
            i += 1
    return issues


def main() -> int:
    parser = argparse.ArgumentParser(
        description="Reject demo recordings containing 1-6 frame flashes or luma spikes."
    )
    parser.add_argument("video", type=Path, help="Path to MP4/MOV demo video")
    args = parser.parse_args()
    if not args.video.is_file():
        print(f"verify-demo-video: file not found: {args.video}", file=sys.stderr)
        return 2
    frames = extract_gray_frames(args.video)
    if not frames:
        print(f"verify-demo-video: decoded zero frames from {args.video}", file=sys.stderr)
        return 2
    issues = detect_flashes(frames)
    if issues:
        print(
            f"verify-demo-video: FAILED ({len(issues)} transient flash/spike artifact(s) in {args.video}):",
            file=sys.stderr,
        )
        for issue in issues:
            print(f"  - {issue}", file=sys.stderr)
        return 1
    print(f"verify-demo-video: OK ({len(frames)} frames at {SAMPLE_FPS}fps, 0 flashes)")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
