#!/usr/bin/env python3
"""Measure client presentation in an isolated high-refresh wlroots output."""
import argparse
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import time

# The child samples the same PTY the user's shell would see. Every marker
# acknowledges one input chord and records any bytes that leaked through it.
ZOOM_PROBE = """\
import json, os, select, subprocess, sys, tty
from pathlib import Path
tty.setraw(0)
with open(sys.argv[1], "w", buffering=1) as log:
    def report(received):
        size = subprocess.check_output(["stty", "size"], stdin=0).split()
        print(json.dumps([list(map(int, size)), received.hex()]), file=log)
    report(b"")
    received = bytearray()
    done = Path(sys.argv[1]).with_suffix(".done")
    while not done.exists():
        if not select.select([0], [], [], 0.05)[0]:
            continue
        chunk = os.read(0, 1)
        if not chunk:
            break
        if chunk == b"|":
            report(received)
            received.clear()
        else:
            received.extend(chunk)
"""


def verify_zoom(binary_environment, capture, app):
    def report(index):
        until = time.monotonic() + 3
        while time.monotonic() < until and app.poll() is None:
            if capture.exists():
                rows = capture.read_text().splitlines()
                if len(rows) > index:
                    size, data = json.loads(rows[index])
                    assert not data, f"zoom step {index} leaked bytes {data} into the PTY"
                    return tuple(size)
            time.sleep(.01)
        raise RuntimeError(f"zoom step {index} did not reach the PTY marker")

    original = report(0)
    previous = original
    steps = [
        ("equal", 1), ("minus", -1), ("plus", 1), ("0", 0),
        ("KP_Add", 1), ("KP_Subtract", -1), ("KP_Add", 1), ("KP_0", 0),
    ]
    # One virtual keyboard and one keymap for the entire sequence. Recreating
    # the device for each chord races its initial keymap/focus against keydown.
    # Put the marker directly behind the chord to exercise application event
    # ordering; pause between groups so the PTY child can sample the last one.
    sequence = ["wtype", "-s", "100"]
    for key, _ in steps:
        sequence.extend(["-M", "ctrl", "-k", key, "-m", "ctrl", "-k", "bar", "-s", "180"])
    subprocess.run(sequence, env=binary_environment, check=True, timeout=8)
    observations = [original]
    for index, (key, direction) in enumerate(steps, 1):
        current = report(index)
        if direction == 0:
            assert current == original, f"Ctrl+{key}: reset gave {current}, expected {original}"
        else:
            deltas = [(before - after) * direction for before, after in zip(previous, current)]
            assert min(deltas) >= 0 and max(deltas) > 0, f"Ctrl+{key}: {previous} -> {current}"
        observations.append(current)
        previous = current
    print(f"Zoom through SDL/Wayland: eight chords resized/reset stty rows and columns; "
          f"stty measurements {observations}, zero shortcut bytes in the PTY", flush=True)


parser = argparse.ArgumentParser()
parser.add_argument("--hz", type=int, default=144)
parser.add_argument("--snapshot", type=Path, help="Save a frame from the isolated interactive test")
parser.add_argument("--interactive", action="store_true", help="Exercise SDL keyboard input, PTY and live theme changes")
parser.add_argument("--binary", type=Path, default=Path(__file__).resolve().parents[1] / "target/release/omaterm")
args = parser.parse_args()
if not 60 <= args.hz <= 360:
    parser.error("--hz must be 60..360")
with tempfile.TemporaryDirectory(prefix="mt-compositor-") as directory:
    runtime = Path(directory)
    environment = dict(os.environ, XDG_RUNTIME_DIR=directory, WLR_BACKENDS="headless",
                       WLR_HEADLESS_OUTPUTS="1", WLR_LIBINPUT_NO_DEVICES="1")
    environment["XDG_CONFIG_HOME"] = str(runtime / "config")
    for key in ("WAYLAND_DISPLAY","SWAYSOCK","DISPLAY","WAYLAND_SOCKET","I3SOCK"):
        environment.pop(key,None)
    # A headless backend has no primary DRM node to select. Prefer a render-only
    # node on the AMD adapter when available, leaving the live compositor alone.
    nodes = sorted(Path("/dev/dri").glob("renderD*"))
    for node in nodes:
        vendor = Path("/sys/class/drm") / node.name / "device/vendor"
        if vendor.exists() and vendor.read_text().strip()=="0x1002":
            environment["WLR_RENDER_DRM_DEVICE"] = str(node)
            break
    config = runtime / "sway.conf"
    config.write_text(f"output * mode --custom 1920x1080@{args.hz}Hz\ndefault_border none\n")
    with (runtime/"log").open("w+") as logs:
        server=subprocess.Popen(["sway","-c",str(config)],env=environment,stdout=logs,stderr=logs)
        try:
            for _ in range(200):
                displays=[p for p in runtime.glob("wayland-*") if p.is_socket()]
                ipc=list(runtime.glob("sway-ipc*.sock"))
                if displays and ipc:
                    break
                if server.poll() is not None:
                    logs.seek(0)
                    raise RuntimeError(logs.read())
                time.sleep(.025)
            else:
                raise RuntimeError("isolated compositor did not start")
            environment.update(WAYLAND_DISPLAY=displays[0].name,SWAYSOCK=str(ipc[0]))
            output=json.loads(subprocess.check_output(["swaymsg","-t","get_outputs","-r"],env=environment))[0]
            mode=output["current_mode"]
            print(f'virtual output {output["name"]}: {mode}',flush=True)
            if abs(mode["refresh"]/1000-args.hz)>1:
                raise RuntimeError("The virtual compositor did not apply the requested refresh rate")
            if args.interactive:
                state = Path(os.environ.get("XDG_STATE_HOME", Path.home()/".local/state"))
                trial = runtime/"state/omarchy/current/theme"
                trial.mkdir(parents=True)
                for name in ("ghostty.conf", "colors.toml"):
                    shutil.copyfile(state/"omarchy/current/theme"/name, trial/name)
                environment["XDG_STATE_HOME"] = str(runtime/"state")
                result = runtime/"result"
                zoom_probe = runtime/"zoom-probe.py"
                zoom_probe.write_text(ZOOM_PROBE)
                zoom_capture = runtime/"zoom.jsonl"
                command = 'printf "Metalterm   Wayland / Vulkan\\r\\n$ "; IFS= read -r text; printf %s "$text" > "$1"; exec python3 "$2" "$3"'
                app = subprocess.Popen([str(args.binary.resolve()), "-e", "/bin/sh", "-c", command, "sh", str(result), str(zoom_probe), str(zoom_capture)],env=environment)
                try:
                    def is_focused(node):
                        if node.get("pid") == app.pid and node.get("focused"):
                            return True
                        return any(is_focused(n) for n in node.get("nodes",[])+node.get("floating_nodes",[]))
                    for _ in range(100):
                        tree=json.loads(subprocess.check_output(["swaymsg","-t","get_tree","-r"],env=environment))
                        if is_focused(tree): break
                        time.sleep(.025)
                    else: raise RuntimeError("test terminal missed Wayland focus")
                    time.sleep(.4)
                    subprocess.run(["wtype","-s","300","-d","45","vulkax","-k","BackSpace","n","-k","Return"],env=environment,check=True)
                    for _ in range(100):
                        if result.exists(): break
                        time.sleep(.02)
                    received=result.read_bytes()
                    assert received==b"vulkan", f"SDL keyboard to PTY round trip returned {received!r}"
                    print("SDL text + Backspace + Return reached a real Wayland PTY",flush=True)
                    verify_zoom(environment, zoom_capture, app)
                    if args.snapshot:
                        subprocess.run(["grim","-o",output["name"],str(args.snapshot.resolve())],env=environment,check=True)
                    # Each update must reach pixels in the composited terminal.
                    template=(trial/"ghostty.conf").read_text()
                    for index, color in enumerate(("#183456", "#385324", "#184a5b")):
                        text="\n".join("background = "+color if line.strip().startswith("background =") else line for line in template.splitlines())+"\n"
                        if index == 1:
                            # Exercise Omarchy replacing the whole active directory.
                            replacement = trial.with_name("next-theme")
                            shutil.copytree(trial, replacement)
                            (replacement / "ghostty.conf").write_text(text)
                            trial.rename(trial.with_name("previous-theme"))
                            replacement.rename(trial)
                        else:
                            (trial/"ghostty.conf").write_text(text)
                        expected=bytes.fromhex(color[1:])
                        for _ in range(30):
                            ppm=subprocess.check_output(["grim","-o",output["name"],"-t","ppm","-"],env=environment)
                            raw=ppm.split(b"\n",3)[3]
                            i=3*(900*1920+1000)
                            if raw[i:i+3]==expected: break
                            time.sleep(.08)
                        else: raise RuntimeError(f"missing composited theme color {color}, sampled {raw[i:i+3].hex()}")
                    print("Live color change, directory replacement and subsequent theme change reached composited pixels",flush=True)
                    zoom_capture.with_suffix(".done").touch()
                    assert app.wait(timeout=8)==0
                finally:
                    if app.poll() is None: app.terminate()
                    app.wait()
            else:
                subprocess.run([str(args.binary.resolve()),"--measure"],env=environment,timeout=35,check=True)
        finally:
            if server.poll() is None:
                server.terminate()
            try:
                server.wait(timeout=5)
            except subprocess.TimeoutExpired:
                server.kill()
                server.wait()
