"""Compare every expected offscreen Vulkan and Metal frame as RGBA8 sRGB."""
import argparse
from pathlib import Path
import sys

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("bundle", type=Path)
parser.add_argument("--reference", choices=("metal", "vulkan-original", "vulkan-original-literal"), default="metal")
parser.add_argument("--channel-tolerance", type=int, default=0, choices=range(256), metavar="0..255")
parser.add_argument("--diff-dir", type=Path, help="save absolute per-channel differences as raw RGBA8")
args = parser.parse_args()
scene = (args.bundle / "input" / "scene.txt").read_text().split()
width, height = map(int, scene[:2])
pixels = width * height
rows = [row.split() for row in (args.bundle / "input" / "frames.txt").read_text().splitlines()]
expected_modes = {"shatter", "iris", "undertow", "echo", "bleed", "unravel", "recede", "sublime"}
expected_times = {0, 8, 16, 33, 67, 101, 159, 231, 315, 483, 611, 799}
expected = {(mode, age, f"{mode}-{age:03d}.rgba") for mode in expected_modes for age in expected_times}
if len(rows) != len(expected) or {(mode, int(age), name) for mode, age, name in rows} != expected:
    sys.exit("Manifest does not contain the complete 8-mode × 12-time test matrix")
if args.diff_dir:
    args.diff_dir.mkdir(exist_ok=False, parents=True)
print("frame\tchanged_pixels\tover_tolerance\tmax_channel_delta\tmean_abs_channel_delta")
total_over = total_changed = max_delta = 0
for mode, age, name in rows:
    left, right = ((args.bundle / source / name).read_bytes() for source in (args.reference, "vulkan"))
    if len(left) != 4*pixels or len(right) != 4*pixels:
        sys.exit(f"Unexpected frame size: {name}")
    if int(age) == 0:
        for label, frame in ((args.reference, left), ("vulkan", right)):
            ink = sum(any(frame[i:i+3]) for i in range(0, len(frame), 4))
            if ink <= 30:
                sys.exit(f"Missing initial glyph: {label}/{name}")
    diff = bytes(abs(a-b) for a, b in zip(left, right))
    peaks = [max(diff[i:i+4]) for i in range(0, len(diff), 4)]
    changed = sum(x != 0 for x in peaks)
    over = sum(x > args.channel_tolerance for x in peaks)
    peak = max(peaks)
    print(f"{name}\t{changed}\t{over}\t{peak}\t{sum(diff)/len(diff):.8f}")
    if args.diff_dir:
        (args.diff_dir / name).write_bytes(diff)
    total_over += over
    total_changed += changed
    max_delta = max(max_delta, peak)
print(f"frames={len(rows)} differing_pixels={total_changed} over_tolerance={total_over} max_channel_delta={max_delta} tolerance={args.channel_tolerance}")
sys.exit(int(total_over != 0))
