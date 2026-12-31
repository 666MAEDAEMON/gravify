"""Starts a built gravify and looks at its window: does it stay open, and is there something in it?

    python tools/start-check.py <program> <folder for the picture> [name]

For the computers of GitHub. It needs a desktop: `xvfb-run -a -s "-screen 0 1440x900x24"` on Linux, with ImageMagick.
Nobody is signed in there, so the page to sign in is what it sees. It never clicks anything.
"""
import os
import platform
import shutil
import struct
import subprocess
import sys
import time
from pathlib import Path

# The program has this long to show something. It is watched for the first number of seconds in any case.
AT_LEAST, AT_MOST = 12, 60
# The bar with the buttons of the window and the rounded corners say nothing about the content.
MARGIN = 80
# A window that is not drawn has one color, and a page with a gradient, a picture and text has hundreds.
COLORS = 16

SWIFT = """
import CoreGraphics
import Foundation
let pid = Int(CommandLine.arguments[1])!
let list = CGWindowListCopyWindowInfo([.optionOnScreenOnly], kCGNullWindowID) as! [[String: Any]]
for w in list where w["kCGWindowOwnerPID"] as? Int == pid && w["kCGWindowLayer"] as? Int == 0 {
    let b = w["kCGWindowBounds"] as! [String: Double]
    let wide = Double(CGDisplayBounds(CGMainDisplayID()).width)
    print(b["X"]!, b["Y"]!, b["Width"]!, b["Height"]!, wide)
    break
}
"""

POWERSHELL = r"""
param([int]$Id, [string]$To)
Add-Type -AssemblyName System.Drawing
Add-Type @'
using System; using System.Runtime.InteropServices;
public static class Look {
  public struct R { public int l, t, r, b; }
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr w, out R r);
  [DllImport("user32.dll")] public static extern int GetSystemMetrics(int i);
}
'@
[void][Look]::SetProcessDPIAware()
$window = (Get-Process -Id $Id).MainWindowHandle
$r = New-Object Look+R
if ($window -eq 0 -or -not [Look]::GetWindowRect($window, [ref]$r)) { return }
$w, $h = [Look]::GetSystemMetrics(0), [Look]::GetSystemMetrics(1)
$all = New-Object Drawing.Bitmap $w, $h
[Drawing.Graphics]::FromImage($all).CopyFromScreen(0, 0, 0, 0, $all.Size)
$all.Save("$To.bmp", [Drawing.Imaging.ImageFormat]::Bmp)
$all.Save("$To.png", [Drawing.Imaging.ImageFormat]::Png)
"$($r.l) $($r.t) $($r.r - $r.l) $($r.b - $r.t) $w"
"""


def said(*command):
    done = subprocess.run(command, capture_output=True, text=True, timeout=120)
    if done.returncode:
        print(f"{command[0]}: {done.stderr.strip()}")
    return done.stdout.strip()


def photograph(pid, to):
    """Makes `to`.png and `to`.bmp of the screen. Returns where the window is in it, or None."""
    system = platform.system()
    if system == "Windows":
        script = to.with_name("look.ps1")
        script.write_text(POWERSHELL, encoding="utf-8")
        place = said("pwsh", "-NoProfile", "-File", str(script), str(pid), str(to))
        script.unlink()
    elif system == "Darwin":
        script = to.with_name("look.swift")
        viewer = to.with_name("look")
        if not viewer.exists():
            script.write_text(SWIFT, encoding="utf-8")
            said("swiftc", str(script), "-o", str(viewer))
        place = said(str(viewer), str(pid))
        said("screencapture", "-x", f"{to}.png")
        said("sips", "-s", "format", "bmp", f"{to}.png", "--out", f"{to}.bmp")
    else:
        said("import", "-window", "root", f"{to}.png")
        said("convert", f"{to}.png", f"BMP3:{to}.bmp")
        # The largest window of that name. An AppImage starts the program as another process.
        found = [line.split() for line in said("xwininfo", "-root", "-tree").splitlines() if '"gravify"' in line.lower()]
        sizes = [w for line in found for w in line if w.count("+") == 2 and "x" in w]
        place = ""
        if sizes:
            size, x, y = max(sizes, key=lambda s: int(s.split("x")[0])).split("+")
            place = f"{x} {y} {size.replace('x', ' ')} 0"
    if not place:
        return None
    x, y, wide, high, screen = map(float, place.split())
    # macOS counts in points, and a picture of a sharp display has more pixels than those.
    scale = bitmap(f"{to}.bmp")[0] / screen if screen else 1.0
    return [round(v * scale) for v in (x, y, wide, high, MARGIN)]


def bitmap(path):
    data = Path(path).read_bytes()
    start, = struct.unpack_from("<I", data, 10)
    wide, high, _, bits = struct.unpack_from("<iiHH", data, 18)
    return wide, high, bits // 8, data[start:]


def colors(path, place):
    """How many colors there are inside the window."""
    wide, high, size, pixels = bitmap(path)
    row = (wide * size + 3) // 4 * 4
    x, y, w, h, margin = place
    left, right = max(x + margin, 0), min(x + w - margin, wide)
    seen = set()
    for line in range(max(y + margin, 0), min(y + h - margin, abs(high))):
        # The lowest row comes first, unless the height is negative.
        at = (line if high < 0 else high - 1 - line) * row
        part = pixels[at + left * size:at + right * size]
        seen.update(part[i:i + 3] for i in range(0, len(part), size))
    return len(seen)


def check(program, out, name):
    out.mkdir(parents=True, exist_ok=True)
    to = (out / name).resolve()
    log = open(f"{to}.txt", "w+", encoding="utf-8", errors="replace")
    env = {**os.environ, "RUST_GLASS_TRACE": f"{to}-frames.txt"}
    began = time.monotonic()
    running = subprocess.Popen([program], stdout=log, stderr=subprocess.STDOUT, env=env)
    trouble = "it has no window"
    try:
        while time.monotonic() - began < AT_MOST:
            time.sleep(3)
            if running.poll() is not None:
                trouble = f"it ended by itself with {running.returncode}"
                break
            if time.monotonic() - began < AT_LEAST:
                continue
            place = photograph(running.pid, to)
            if not place:
                continue
            count = colors(f"{to}.bmp", place)
            trouble = f"the window has {count} colors" if count < COLORS else None
            print(f"{name}: window at {place[:4]}, {count} colors")
            if not trouble:
                break
        # Nothing it does later may end it either, and taking the picture took a while.
        if not trouble and running.poll() is not None:
            trouble = f"it ended by itself with {running.returncode}"
    finally:
        running.kill()
        running.wait()
        log.close()
        for file in (Path(f"{to}.bmp"), out / "look", out / "look.swift"):
            file.unlink(missing_ok=True)
    print(Path(f"{to}.txt").read_text(encoding="utf-8", errors="replace"))
    frames = Path(f"{to}-frames.txt")
    if frames.exists():
        print("\n".join(frames.read_text(encoding="utf-8").splitlines()[:12]))
    if trouble:
        sys.exit(f"{name}: {trouble}")
    print(f"{name}: fine")


if __name__ == "__main__":
    if len(sys.argv) < 3:
        sys.exit(__doc__)
    path = sys.argv[1]
    check(shutil.which(path) or path, Path(sys.argv[2]), sys.argv[3] if len(sys.argv) > 3 else "window")
