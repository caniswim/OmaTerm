#!/usr/bin/env python3
"""Compare composited Foot and OmaTerm backgrounds on an isolated Wayland output."""
import argparse
import json
import os
from pathlib import Path
import subprocess
import tempfile
import time

parser = argparse.ArgumentParser()
parser.add_argument("binary", type=Path)
args = parser.parse_args()
binary = args.binary.resolve()
with tempfile.TemporaryDirectory(prefix="omaterm-alpha-") as tmp:
    root = Path(tmp)
    env = dict(os.environ, XDG_RUNTIME_DIR=tmp, XDG_STATE_HOME=str(root / "state"),
               XDG_CONFIG_HOME=str(root / "config"), WLR_BACKENDS="headless",
               WLR_HEADLESS_OUTPUTS="1", WLR_LIBINPUT_NO_DEVICES="1")
    for key in ("WAYLAND_DISPLAY", "SWAYSOCK", "DISPLAY", "WAYLAND_SOCKET", "I3SOCK"):
        env.pop(key, None)
    for node in sorted(Path("/dev/dri").glob("renderD*")):
        vendor = Path("/sys/class/drm") / node.name / "device/vendor"
        if vendor.exists() and vendor.read_text().strip() == "0x1002":
            env["WLR_RENDER_DRM_DEVICE"] = str(node)
            break
    sway_conf = root / "sway.conf"
    sway_conf.write_text("output * mode --custom 640x480@60Hz\ndefault_border none\n"
                         'for_window [app_id="alpha-sample"] floating enable, resize set 440 320, move position 60 60\n')
    theme = root / "state/omarchy/current/theme"
    theme.mkdir(parents=True)
    (theme / "ghostty.conf").write_text("background=#f0b478\nforeground=#e8f5f8\ncursor-color=#000000\n" +
                                        "".join(f"palette={i}=#000000\n" for i in range(16)))
    conf = root / "config/omaterm/foot.ini"
    conf.parent.mkdir(parents=True)

    def wait_for(get):
        for _ in range(200):
            value = get()
            if value:
                return value
            time.sleep(.025)
        raise RuntimeError("isolated compositor or test window did not become ready")

    def window(app_id):
        tree = json.loads(subprocess.check_output(["swaymsg", "-r", "-t", "get_tree"], env=env))
        def scan(node):
            if node.get("app_id") == app_id:
                return node["rect"]
            for child in node["nodes"] + node["floating_nodes"]:
                rect = scan(child)
                if rect:
                    return rect
        return scan(tree)

    def sample(positions):
        ppm = subprocess.check_output(["grim", "-o", "HEADLESS-1", "-t", "ppm", "-"], env=env)
        header, dims, depth, data = ppm.split(b"\n", 3)
        assert header == b"P6" and depth == b"255"
        width = int(dims.split()[0])
        return [tuple(data[(y*width+x)*3:(y*width+x)*3+3]) for x,y in positions]

    with (root / "process.log").open("w+") as logs:
        server = subprocess.Popen(["sway", "-c", str(sway_conf)], env=env, stdout=logs, stderr=logs)
        clients = []
        def launch(args):
            app = subprocess.Popen(args, env=env, stdout=logs, stderr=logs)
            clients.append(app)
            return app
        try:
            display = wait_for(lambda: next((p.name for p in root.glob("wayland-*") if p.is_socket()), None))
            ipc = wait_for(lambda: next(iter(root.glob("sway-ipc*.sock")), None))
            env.update(WAYLAND_DISPLAY=display, SWAYSOCK=str(ipc))
            # Fill the output with two solid colours. Run the sample window
            # floating above it at the same coordinates in both clients.
            base_conf = root / "base.ini"
            base_conf.write_text("font=monospace:size=10\npad=0x0\n")
            maker = ("import os,time; cols,rows=os.get_terminal_size(); "
                     "line='\\033[48;2;22;47;197m'+' '*(cols//2)+'\\033[48;2;180;40;115m'+' '*(cols-cols//2); "
                     "print('\\033[?25l'+'\\r\\n'.join([line]*rows),end='',flush=True); time.sleep(40)")
            launch(["foot", "-c", str(base_conf), "--app-id=pattern", "python3", "-c", maker])
            wait_for(lambda: window("pattern"))
            time.sleep(.3)
            locations = [(87,83),(390,83),(87,145),(390,145),(87,104),(390,104)]
            behind = sample(locations)
            assert len(set(behind)) == 2, behind
            for alpha in (0.5,0.85,1.0):
                conf.write_text(f"font=monospace:size=12\npad=14x14\n[colors-dark]\n"
                                f"alpha={alpha}\nalpha-mode=all\nbackground=f0b478\nforeground=e8f5f8\nblur=no\n")
                captures = []
                for exe in (["foot","-c",str(conf),"--app-id=alpha-sample"],
                            [str(binary),"--app-id=alpha-sample","-e"]):
                    command = "printf '\\033[?25l\\033[48;2;40;160;240m%-36s\\033[0m\\r\\n\\033[38;2;175;75;220;7m%-36s\\033[0m' '' ''; sleep 10"
                    app = launch(exe+["/bin/sh","-c",command])
                    wait_for(lambda: window("alpha-sample"))
                    time.sleep(.35)
                    captures.append(sample(locations))
                    assert captures[-1][-2:] == [(175,75,220)] * 2, (exe, captures[-1])
                    if alpha == 0.85:
                        subprocess.check_output(["swaymsg", '[app_id="alpha-sample"] fullscreen enable'], env=env)
                        time.sleep(.2)
                        opaque = sample([(27,23),(330,23),(27,85),(330,85)])
                        assert opaque == [(40,160,240)] * 2 + [(240,180,120)] * 2, opaque
                    app.terminate()
                    app.wait(timeout=5)
                    wait_for(lambda: window("alpha-sample") is None)
                assert len(set(captures[0])) >= (2 if alpha == 1.0 else 4), captures
                differences = [abs(a-b) for ca,cb in zip(*captures) for a,b in zip(ca,cb)]
                print(f"alpha={alpha:.2f}, wallpaper={behind[:2]}, Foot={captures[0]}, OmaTerm={captures[1]}, max delta={max(differences)}",flush=True)
                assert captures[0] == captures[1], "composited RGB mismatch"
        except BaseException:
            logs.flush()
            logs.seek(0)
            print(logs.read()[-5000:])
            raise
        finally:
            for proc in reversed(clients+[server]):
                if proc.poll() is None:
                    proc.terminate()
                    proc.wait(timeout=5)
