#!/usr/bin/env python3
"""Compare Foot and OmaTerm PTY geometry and composited text at 1× and 1.5×.

Requires sway, foot, grim, fontconfig, JetBrainsMono Nerd Font and Pillow.
All configuration, compositor sockets and process logs live in a temporary directory.
"""
import argparse
from contextlib import contextmanager
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile
import time

from PIL import Image, ImageChops

WIDTH, HEIGHT = 1920, 1080
BACKGROUND = (242, 240, 223)
ALPHA = 0.85
ROW = "Mgyw8l|3O0 Áéíç     café"
CHILD = """
import os, sys, time
from pathlib import Path
time.sleep(.6)
size = os.get_terminal_size(1)
sample = "\\033[?25l\\033[2J\\033[H\\033[38;2;255;255;255m\\033[48;2;0;0;0m" + sys.argv[2]
sample += "\\033[0m\\r\\n\\033[1mABCdef123\\033[0m \\033[3mABCdef123\\033[0m"
print(sample, end="", flush=True)
Path(sys.argv[1]).write_text(f"{size.columns} {size.lines}")
time.sleep(20)
"""


@contextmanager
def process(args, env, log):
    app = subprocess.Popen(args, env=env, stdout=log, stderr=log)
    try:
        yield app
    finally:
        if app.poll() is None:
            app.terminate()
            app.wait(timeout=5)


def wait_for(check, app, log_path):
    until = time.monotonic() + 8
    while time.monotonic() < until and app.poll() is None:
        value = check()
        if value:
            return value
        time.sleep(.03)
    raise RuntimeError(f"Timed out waiting for {app.args[0]}\n{log_path.read_text()}")


def capture(command, root, env, output, scale):
    report = root / ("foot.size" if command[0] == "foot" else "omaterm.size")
    log_path = report.with_suffix(".log")
    with log_path.open("w") as log, process(
        command + [sys.executable, "-c", CHILD, str(report), ROW], env, log
    ) as app:
        data = wait_for(lambda: report.exists() and report.read_text().split(), app, log_path)
        time.sleep(.4)  # Let the compositor present the child's output and entrance effects settle.
        ppm = subprocess.check_output(["grim", "-s", str(scale), "-o", output, "-t", "ppm", "-"], env=env)
        header, dims, depth, rgb = ppm.split(b"\n", 3)
        assert header == b"P6" and depth == b"255" and dims == f"{WIDTH} {HEIGHT}".encode()
        return tuple(map(int, data)), Image.frombytes("RGB", (WIDTH, HEIGHT), rgb)


def compare(binary, family, scale):
    with tempfile.TemporaryDirectory(prefix="omaterm-foot-text-") as tmp:
        root = Path(tmp)
        env = dict(os.environ, XDG_RUNTIME_DIR=tmp, XDG_CONFIG_HOME=str(root / "config"),
                   XDG_STATE_HOME=str(root / "state"), SDL_VIDEODRIVER="wayland",
                   WLR_BACKENDS="headless", WLR_HEADLESS_OUTPUTS="1", WLR_LIBINPUT_NO_DEVICES="1")
        for key in ("WAYLAND_DISPLAY", "WAYLAND_SOCKET", "SWAYSOCK", "DISPLAY", "I3SOCK"):
            env.pop(key, None)
        if "WLR_RENDER_DRM_DEVICE" not in env:
            nodes = sorted(Path("/dev/dri").glob("renderD*"))
            if nodes:
                env["WLR_RENDER_DRM_DEVICE"] = str(nodes[0])
        conf = root / "config/omaterm/foot.ini"
        conf.parent.mkdir(parents=True)
        conf.write_text(f"[main]\nfont={family}:size=11.5\npad=14x14\nworkers=0\n"
                        "[cursor]\nblink=no\n"
                        + "".join(f"[colors-{mode}]\nforeground=24635a\nbackground=f2f0df\n"
                                  f"alpha={ALPHA}\nalpha-mode=all\nblur=no\n" for mode in ("dark", "light")))
        theme = root / "state/omarchy/current/theme"
        theme.mkdir(parents=True)
        (theme / "ghostty.conf").write_text("background=#f2f0df\nforeground=#24635a\n" +
                                            "".join(f"palette={i}=#000000\n" for i in range(16)))
        sway = root / "sway.conf"
        sway.write_text(f"output * mode --custom {WIDTH}x{HEIGHT}@60Hz\noutput * scale {scale}\n"
                        "output * bg #000000 solid_color\ndefault_border none\n")
        log_path = root / "sway.log"
        with log_path.open("w") as log, process(["sway", "-c", str(sway)], env, log) as server:
            env["WAYLAND_DISPLAY"] = wait_for(lambda: next((p.name for p in root.glob("wayland-*")
                                                            if p.is_socket()), None), server, log_path)
            env["SWAYSOCK"] = str(wait_for(lambda: next(root.glob("sway-ipc*.sock"), None), server, log_path))
            output = json.loads(subprocess.check_output(["swaymsg", "-t", "get_outputs", "-r"], env=env))[0]
            assert output["scale"] == scale
            grid, reference = capture(["foot", "-c", str(conf), "--log-colorize=never", "-d", "info"],
                                      root, env, output["name"], scale)
            actual_grid, actual = capture([str(binary), "-e"], root, env, output["name"], scale)
        assert actual_grid == grid, f"scale={scale}, OmaTerm {actual_grid}, Foot {grid}"

        # Extract the reference cell height/width from Foot itself, independent of the font version.
        metric = re.findall(r"cell width=(\d+), height=(\d+)", (root / "foot.log").read_text())
        cw, ch = map(int, metric[-1])
        pad = int(14 * scale)
        assert grid == ((WIDTH - 2 * pad) // cw, (HEIGHT - 2 * pad) // ch)
        assert reference.getpixel((pad, pad)) == (0, 0, 0)
        assert reference.getpixel((pad - 1, pad)) != (0, 0, 0)
        assert reference.getpixel((pad, pad - 1)) != (0, 0, 0)
        background = reference.getpixel((0, 0))
        assert all(abs(channel - ALPHA * color) <= 1 for channel, color in zip(background, BACKGROUND))
        assert actual.getpixel((0, 0)) == background

        diff = ImageChops.difference(reference, actual)
        first = (pad, pad, WIDTH - pad, pad + ch)
        assert reference.crop((pad, pad, pad + 10*cw, pad + ch)).convert("L").getextrema() == (0, 255), "missing reference text"
        assert diff.crop(first).getbbox() is None, f"regular glyph pixels differ at scale {scale}"
        second = (pad, pad + ch, WIDTH - pad, pad + 2 * ch)
        for left, right in ((0, 9), (10, 19)):
            area = (pad + left * cw, second[1], pad + right * cw, second[3])
            assert len(reference.crop(area).getcolors(WIDTH * ch)) > 1, "missing styled glyphs"
        peak = max(high for _, high in diff.getextrema())
        assert peak <= 1, f"scale={scale}, peak pixel delta {peak}/255, bounds={diff.getbbox()}"
        outside = diff.copy()
        outside.paste((0, 0, 0), second)
        assert outside.getbbox() is None, f"pixels differ outside styled text at scale {scale}"
        count = sum(n for n, rgb in diff.crop(second).getcolors(WIDTH * ch) if rgb != (0, 0, 0))
        print(f"{scale:g}×  cell {cw}×{ch}, pad {pad}px, PTY {grid[0]}×{grid[1]}, bg {background}; "
              f"regular text exact, {count} styled pixels differ, peak {peak}/255")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path, nargs="?",
                        default=Path(__file__).resolve().parents[1] / "target/release/omaterm")
    parser.add_argument("--font", default="JetBrainsMono Nerd Font")
    args = parser.parse_args()
    families = subprocess.check_output(["fc-match", "-f", "%{family}", args.font], text=True)
    if args.font not in [f.strip() for f in families.split(",")]:
        parser.error(f"requested font {args.font!r} is unavailable (fc-match returned {families!r})")
    for scale in (1., 1.5):
        compare(args.binary.resolve(), args.font, scale)
