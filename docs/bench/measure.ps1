<#
.SYNOPSIS
Benchmarks gravify, Rustify (isolated bench build), or the isolated official Spotify client
across standard desktop scenarios, recording whole-process-tree memory, CPU, handles,
threads, GPU memory, window size, focus safety, host load, and frame times.

.DESCRIPTION
Runs one or more scenarios (default: median of 3 runs) at 2560x1440 without taking window
focus, emitting audio, or sending desktop input. Raw per-second CSVs, trace logs, and run
artifacts are written under %LOCALAPPDATA%\GravifyLab\bench-root\runs\ (never in the repo).

Example (quiet PC final run, full D durations):
  pwsh -NoProfile -File docs/bench/measure.ps1 -Target gravify -Exe "$env:LOCALAPPDATA\GravifyLab\bench-root\bin\gravify.exe" -Scenarios suite -Runs 3

Example (provisional quick check):
  pwsh -NoProfile -File docs/bench/measure.ps1 -Target gravify -Scenarios start,idle,play,resize,tray -Runs 3 -Quick
#>
[CmdletBinding()]
param(
    [ValidateSet('gravify', 'rustify', 'official')]
    [string]$Target = 'gravify',

    [string]$Exe = '',

    [string[]]$Scenarios = @('suite'),

    [int]$Runs = 3,

    [int]$Width = 2560,
    [int]$Height = 1440,

    # Full D scenario durations (seconds)
    [int]$StartSec = 15,
    [int]$IdleSec = 300,
    [int]$PlaySec = 300,
    [int]$BrowseSec = 3600,
    [int]$BrowsePages = 30,
    [int]$MinSec = 300,
    [int]$ScrollSec = 45,
    [int]$ResizeSec = 36,
    [int]$MenuSec = 30,
    [int]$PageSec = 60,

    # Warmup settle time before scenario actions begin (seconds)
    [int]$WarmupSec = 12,

    # Shortens long scenarios for provisional runs while keeping realistic settle windows.
    [switch]$Quick,

    [string]$OutDir = '',
    [string]$SummaryJson = '',
    [string]$ReportMd = '',
    [string]$CatalogFile = '',
    [string]$BuildNote = '',
    [string]$RustifySessionSource = '',

    [switch]$SignedOut,
    [switch]$Provisional,
    [switch]$AllowLongRustify,
    [switch]$SelfTest
)

$ErrorActionPreference = 'Stop'

# ---------------------------------------------------------------------------
# Win32 helper for whole process tree enumeration and zero-focus window ops
# ---------------------------------------------------------------------------
if (-not ('BenchWin' -as [type])) {
    Add-Type -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;

public static class BenchWin {
    public const uint TH32CS_SNAPPROCESS = 0x00000002;
    public const int SW_HIDE = 0;
    public const int SW_SHOWNOACTIVATE = 4;
    public const int SW_SHOWMINNOACTIVE = 7;
    public const int GWL_EXSTYLE = -20;
    public const long WS_EX_NOACTIVATE = 0x08000000L;
    public const uint WM_CLOSE = 0x0010;
    public const uint WM_SYSCOMMAND = 0x0112;
    public const int SC_KEYMENU = 0xF100;
    public const uint SWP_NOSIZE = 0x0001;
    public const uint SWP_NOMOVE = 0x0002;
    public const uint SWP_NOACTIVATE = 0x0010;
    public const uint SWP_FRAMECHANGED = 0x0020;
    public const uint SWP_NOOWNERZORDER = 0x0200;
    public static readonly IntPtr HWND_BOTTOM = new IntPtr(1);

    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
    public struct PROCESSENTRY32W {
        public uint dwSize;
        public uint cntUsage;
        public uint th32ProcessID;
        public IntPtr th32DefaultHeapID;
        public uint th32ModuleID;
        public uint cntThreads;
        public uint th32ParentProcessID;
        public int pcPriClassBase;
        public uint dwFlags;
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 260)]
        public string szExeFile;
    }

    [StructLayout(LayoutKind.Sequential)]
    public struct RECT {
        public int Left, Top, Right, Bottom;
    }

    public delegate bool EnumWindowsProc(IntPtr hWnd, IntPtr lParam);

    [DllImport("kernel32.dll", SetLastError = true)]
    public static extern IntPtr CreateToolhelp32Snapshot(uint dwFlags, uint th32ProcessID);

    [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    public static extern bool Process32FirstW(IntPtr hSnapshot, ref PROCESSENTRY32W lppe);

    [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    public static extern bool Process32NextW(IntPtr hSnapshot, ref PROCESSENTRY32W lppe);

    [DllImport("kernel32.dll", SetLastError = true)]
    public static extern bool CloseHandle(IntPtr hObject);

    [DllImport("user32.dll")]
    public static extern bool EnumWindows(EnumWindowsProc lpEnumFunc, IntPtr lParam);

    [DllImport("user32.dll")]
    public static extern uint GetWindowThreadProcessId(IntPtr hWnd, out uint lpdwProcessId);

    [DllImport("user32.dll")]
    public static extern bool IsWindow(IntPtr hWnd);

    [DllImport("user32.dll")]
    public static extern int GetWindowTextLengthW(IntPtr hWnd);

    [DllImport("user32.dll")]
    public static extern bool IsWindowVisible(IntPtr hWnd);

    [DllImport("user32.dll")]
    public static extern bool IsIconic(IntPtr hWnd);

    [DllImport("user32.dll")]
    public static extern bool GetWindowRect(IntPtr hWnd, out RECT lpRect);

    [DllImport("user32.dll")]
    public static extern IntPtr GetForegroundWindow();

    [DllImport("user32.dll")]
    public static extern bool SetWindowPos(IntPtr hWnd, IntPtr hWndInsertAfter, int X, int Y, int cx, int cy, uint uFlags);

    [DllImport("user32.dll")]
    public static extern bool ShowWindow(IntPtr hWnd, int nCmdShow);

    [DllImport("user32.dll")]
    public static extern bool PostMessageW(IntPtr hWnd, uint Msg, IntPtr wParam, IntPtr lParam);

    [DllImport("user32.dll")]
    public static extern bool SetProcessDpiAwarenessContext(IntPtr value);

    [DllImport("user32.dll", EntryPoint = "GetWindowLongPtrW", SetLastError = true)]
    public static extern IntPtr GetWindowLongPtrW(IntPtr hWnd, int nIndex);

    [DllImport("user32.dll", EntryPoint = "SetWindowLongPtrW", SetLastError = true)]
    public static extern IntPtr SetWindowLongPtrW(IntPtr hWnd, int nIndex, IntPtr dwNewLong);

    public static int[] GetProcessTree(int rootPid) {
        var children = new Dictionary<int, List<int>>();
        var alive = new HashSet<int>();
        IntPtr snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if (snap == IntPtr.Zero || snap == new IntPtr(-1)) {
            return new int[] { rootPid };
        }
        try {
            var entry = new PROCESSENTRY32W();
            entry.dwSize = (uint)Marshal.SizeOf(typeof(PROCESSENTRY32W));
            if (Process32FirstW(snap, ref entry)) {
                do {
                    int pid = (int)entry.th32ProcessID;
                    int ppid = (int)entry.th32ParentProcessID;
                    alive.Add(pid);
                    List<int> list;
                    if (!children.TryGetValue(ppid, out list)) {
                        list = new List<int>();
                        children[ppid] = list;
                    }
                    list.Add(pid);
                } while (Process32NextW(snap, ref entry));
            }
        } finally {
            CloseHandle(snap);
        }

        var result = new List<int>();
        var seen = new HashSet<int>();
        var queue = new Queue<int>();
        if (alive.Contains(rootPid)) {
            queue.Enqueue(rootPid);
            seen.Add(rootPid);
        }
        while (queue.Count > 0) {
            int cur = queue.Dequeue();
            result.Add(cur);
            List<int> kids;
            if (children.TryGetValue(cur, out kids)) {
                foreach (int kid in kids) {
                    if (seen.Add(kid)) {
                        queue.Enqueue(kid);
                    }
                }
            }
        }
        return result.ToArray();
    }

    public static IntPtr FindMainWindow(int[] pids, bool visibleOnly) {
        var pidSet = new HashSet<int>(pids);
        IntPtr best = IntPtr.Zero;
        long bestArea = -1;
        EnumWindows((h, l) => {
            uint p;
            GetWindowThreadProcessId(h, out p);
            if (!pidSet.Contains((int)p)) return true;
            bool vis = IsWindowVisible(h);
            if (visibleOnly && !vis) return true;
            RECT r;
            GetWindowRect(h, out r);
            long w = Math.Max(0, r.Right - r.Left);
            long ht = Math.Max(0, r.Bottom - r.Top);
            // Skip tiny helper/IME/tray windows (e.g. 16x16 winit/DXGI helper windows)
            if (visibleOnly && (w < 300 || ht < 200)) return true;
            if (!visibleOnly && GetWindowTextLengthW(h) == 0 && (w < 300 || ht < 200)) return true;
            long area = w * ht;
            if (area > bestArea || (best == IntPtr.Zero && !visibleOnly)) {
                bestArea = area;
                best = h;
            }
            return true;
        }, IntPtr.Zero);
        return best;
    }

    public static int GetForegroundPid() {
        IntPtr fg = GetForegroundWindow();
        if (fg == IntPtr.Zero) return 0;
        uint p;
        GetWindowThreadProcessId(fg, out p);
        return (int)p;
    }

    public static int[] GetWindowSize(IntPtr hwnd) {
        if (hwnd == IntPtr.Zero) return new int[] { 0, 0 };
        RECT r;
        if (!GetWindowRect(hwnd, out r)) return new int[] { 0, 0 };
        return new int[] { Math.Max(0, r.Right - r.Left), Math.Max(0, r.Bottom - r.Top) };
    }

    public static bool EnsureNoActivateStyle(IntPtr hwnd) {
        if (hwnd == IntPtr.Zero || !IsWindow(hwnd)) return false;
        long ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE).ToInt64();
        if ((ex & WS_EX_NOACTIVATE) == 0) {
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, new IntPtr(ex | WS_EX_NOACTIVATE));
            SetWindowPos(hwnd, HWND_BOTTOM, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_FRAMECHANGED);
            return true;
        }
        return false;
    }

    public static bool HasNoActivateStyle(IntPtr hwnd) {
        if (hwnd == IntPtr.Zero || !IsWindow(hwnd)) return false;
        return (GetWindowLongPtrW(hwnd, GWL_EXSTYLE).ToInt64() & WS_EX_NOACTIVATE) != 0;
    }

    public static int ApplyNoActivateTree(int[] pids) {
        var pidSet = new HashSet<int>(pids);
        int changed = 0;
        EnumWindows((h, l) => {
            uint p;
            GetWindowThreadProcessId(h, out p);
            if (!pidSet.Contains((int)p)) return true;
            if (EnsureNoActivateStyle(h)) changed++;
            return true;
        }, IntPtr.Zero);
        return changed;
    }

    public static bool ShowNoActivate(IntPtr hwnd) {
        if (hwnd == IntPtr.Zero) return false;
        EnsureNoActivateStyle(hwnd);
        ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        return SetWindowPos(hwnd, HWND_BOTTOM, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER);
    }

    public static bool ResizeNoActivate(IntPtr hwnd, int width, int height) {
        if (hwnd == IntPtr.Zero) return false;
        EnsureNoActivateStyle(hwnd);
        RECT r;
        int x = 0, y = 0;
        if (GetWindowRect(hwnd, out r) && r.Left < -1000) {
            // Preserve off-screen aside placement (GRAVIFY_LAB_ASIDE=1).
            x = r.Left;
            y = r.Top;
        }
        return SetWindowPos(hwnd, HWND_BOTTOM, x, y, width, height, SWP_NOACTIVATE | SWP_NOOWNERZORDER);
    }

    public static bool MinimizeNoActivate(IntPtr hwnd) {
        if (hwnd == IntPtr.Zero) return false;
        return ShowWindow(hwnd, SW_SHOWMINNOACTIVE);
    }

    public static bool HideNoActivate(IntPtr hwnd) {
        if (hwnd == IntPtr.Zero) return false;
        return ShowWindow(hwnd, SW_HIDE);
    }

    public static bool CloseWindow(IntPtr hwnd) {
        if (hwnd == IntPtr.Zero) return false;
        return PostMessageW(hwnd, WM_CLOSE, IntPtr.Zero, IntPtr.Zero);
    }

    public static bool ToggleAppMenuNoActivate(IntPtr hwnd) {
        if (hwnd == IntPtr.Zero) return false;
        return PostMessageW(hwnd, WM_SYSCOMMAND, new IntPtr(SC_KEYMENU), IntPtr.Zero);
    }
}
'@
}

# Per-Monitor V2 DPI awareness so 2560x1440 matches physical pixels.
[void][BenchWin]::SetProcessDpiAwarenessContext([IntPtr](-4))

# ---------------------------------------------------------------------------
# Math & parsing helpers
# ---------------------------------------------------------------------------
function Get-Quantile {
    param([double[]]$Values, [double]$P)
    $clean = @($Values | Where-Object { $null -ne $_ -and -not [double]::IsNaN($_) } | Sort-Object)
    if ($clean.Count -eq 0) { return $null }
    if ($clean.Count -eq 1) { return [math]::Round($clean[0], 3) }
    $idx = $P * ($clean.Count - 1)
    $lo = [int][math]::Floor($idx)
    $hi = [int][math]::Ceiling($idx)
    if ($lo -eq $hi) { return [math]::Round($clean[$lo], 3) }
    $frac = $idx - $lo
    return [math]::Round($clean[$lo] + ($clean[$hi] - $clean[$lo]) * $frac, 3)
}

function Get-Median {
    param([double[]]$Values)
    return Get-Quantile -Values $Values -P 0.5
}

function Parse-GlassTrace {
    param(
        [string]$Path,
        [double]$WindowStartSec = -1.0,
        [double]$WindowEndSec = [double]::PositiveInfinity
    )
    if (-not $Path -or -not (Test-Path $Path)) {
        return [ordered]@{
            available = $false
            frame_count = 0
            first_frame_t_s = $null
            window_frame_count = 0
            ui_p50_ms = $null; ui_p95_ms = $null; ui_p99_ms = $null; ui_max_ms = $null
            encode_p50_ms = $null; encode_p95_ms = $null; encode_p99_ms = $null; encode_max_ms = $null
            cpu_frame_p50_ms = $null; cpu_frame_p95_ms = $null; cpu_frame_p99_ms = $null; cpu_frame_max_ms = $null
            gpu_p50_ms = $null; gpu_p95_ms = $null; gpu_p99_ms = $null; gpu_max_ms = $null
            interval_p50_ms = $null; interval_p95_ms = $null; interval_p99_ms = $null
        }
    }

    $rx = [regex]'^t=([0-9.]+)\s+frame\s+ui\s+([0-9.]+)\s+encode\s+([0-9.]+)\s+gpu\s+([0-9.-]+)\s+interval\s+([0-9.]+)\s+ms'
    $allCount = 0
    $firstT = $null
    $prevT = $null
    $settledT = $null
    $ui = [System.Collections.Generic.List[double]]::new()
    $enc = [System.Collections.Generic.List[double]]::new()
    $cpuF = [System.Collections.Generic.List[double]]::new()
    $gpu = [System.Collections.Generic.List[double]]::new()
    $itv = [System.Collections.Generic.List[double]]::new()

    foreach ($line in [System.IO.File]::ReadLines($Path)) {
        $m = $rx.Match($line)
        if (-not $m.Success) { continue }
        $t = [double]::Parse($m.Groups[1].Value, [Globalization.CultureInfo]::InvariantCulture)
        $allCount++
        if ($null -eq $firstT) { $firstT = $t }
        if ($null -eq $settledT -and $null -ne $prevT -and ($prevT - $firstT) -ge 0.3 -and ($t - $prevT) -ge 1.0) {
            $settledT = $prevT
        }
        $prevT = $t
        if ($t -lt $WindowStartSec -or $t -gt $WindowEndSec) { continue }
        $u = [double]::Parse($m.Groups[2].Value, [Globalization.CultureInfo]::InvariantCulture)
        $e = [double]::Parse($m.Groups[3].Value, [Globalization.CultureInfo]::InvariantCulture)
        $gRaw = $m.Groups[4].Value
        $iv = [double]::Parse($m.Groups[5].Value, [Globalization.CultureInfo]::InvariantCulture)
        $ui.Add($u)
        $enc.Add($e)
        $cpuF.Add($u + $e)
        if ($gRaw -ne '-') {
            $gv = 0.0
            if ([double]::TryParse($gRaw, [Globalization.NumberStyles]::Float, [Globalization.CultureInfo]::InvariantCulture, [ref]$gv)) {
                $gpu.Add($gv)
            }
        }
        if ($iv -gt 0.0 -and $iv -lt 500.0) {
            $itv.Add($iv)
        }
    }

    $uiArr = $ui.ToArray()
    $encArr = $enc.ToArray()
    $cpuArr = $cpuF.ToArray()
    $gpuArr = $gpu.ToArray()
    $itvArr = $itv.ToArray()

    return [ordered]@{
        available = ($allCount -gt 0)
        frame_count = $allCount
        first_frame_t_s = if ($null -ne $firstT) { [math]::Round($firstT, 3) } else { $null }
        settled_frame_t_s = if ($null -ne $settledT) { [math]::Round($settledT, 3) } else { $null }
        window_frame_count = $uiArr.Count
        ui_p50_ms = Get-Quantile $uiArr 0.50
        ui_p95_ms = Get-Quantile $uiArr 0.95
        ui_p99_ms = Get-Quantile $uiArr 0.99
        ui_max_ms = if ($uiArr.Count) { [math]::Round(($uiArr | Measure-Object -Maximum).Maximum, 3) } else { $null }
        encode_p50_ms = Get-Quantile $encArr 0.50
        encode_p95_ms = Get-Quantile $encArr 0.95
        encode_p99_ms = Get-Quantile $encArr 0.99
        encode_max_ms = if ($encArr.Count) { [math]::Round(($encArr | Measure-Object -Maximum).Maximum, 3) } else { $null }
        cpu_frame_p50_ms = Get-Quantile $cpuArr 0.50
        cpu_frame_p95_ms = Get-Quantile $cpuArr 0.95
        cpu_frame_p99_ms = Get-Quantile $cpuArr 0.99
        cpu_frame_max_ms = if ($cpuArr.Count) { [math]::Round(($cpuArr | Measure-Object -Maximum).Maximum, 3) } else { $null }
        gpu_p50_ms = Get-Quantile $gpuArr 0.50
        gpu_p95_ms = Get-Quantile $gpuArr 0.95
        gpu_p99_ms = Get-Quantile $gpuArr 0.99
        gpu_max_ms = if ($gpuArr.Count) { [math]::Round(($gpuArr | Measure-Object -Maximum).Maximum, 3) } else { $null }
        interval_p50_ms = Get-Quantile $itvArr 0.50
        interval_p95_ms = Get-Quantile $itvArr 0.95
        interval_p99_ms = Get-Quantile $itvArr 0.99
    }
}

function Test-SafeIsolationPath {
    param([string]$PathToCheck)
    $full = [IO.Path]::GetFullPath($PathToCheck).TrimEnd('\').ToLowerInvariant()
    $forbidden = @(
        (Join-Path $env:APPDATA 'Spotify'),
        (Join-Path $env:LOCALAPPDATA 'Spotify'),
        (Join-Path $env:APPDATA 'spicetify'),
        (Join-Path $env:LOCALAPPDATA 'rustify'),
        (Join-Path $env:LOCALAPPDATA 'gravify'),
        (Join-Path $env:APPDATA 'gravify')
    ) | ForEach-Object { [IO.Path]::GetFullPath($_).TrimEnd('\').ToLowerInvariant() }
    foreach ($bad in $forbidden) {
        if ($full -eq $bad -or $full.StartsWith("$bad\")) {
            throw "SAFETY BLOCK: refused to use owner app directory '$PathToCheck'."
        }
    }
}

function Assert-RustifyDurationSafe {
    param([int]$DurationSec, [switch]$AllowLong)
    # Access token lasts ~60 min; keep each Rustify run under 38 min (2280s) so it never refreshes or expires.
    if (-not $AllowLong -and $DurationSec -gt 2280) {
        throw "SAFETY BLOCK: Rustify run duration ${DurationSec}s exceeds 2280s (38 min). Keep runs under 40 min or pass -AllowLongRustify with refresh disabled."
    }
}

# ---------------------------------------------------------------------------
# Self-test mode (no app launch, verifies harness math, parser, tree, guards)
# ---------------------------------------------------------------------------
if ($SelfTest) {
    $med = Get-Median @(10.0, 30.0, 20.0)
    if ($med -ne 20.0) { throw "Median test failed: got $med" }
    $p95 = Get-Quantile @(1.0..100.0) 0.95
    if ([math]::Abs($p95 - 95.05) -gt 0.01) { throw "Quantile test failed: got $p95" }

    $tmpTrace = Join-Path $env:TEMP "gravify-bench-selftest-$PID.log"
    try {
        @(
            't=0.412 frame ui 0.80 encode 0.40 gpu 0.25 interval 0.0 ms, 2 passes, 3686 kpx redrawn, 0 kpx captured',
            't=15.100 frame ui 1.20 encode 0.60 gpu 0.30 interval 16.6 ms, 2 passes, 120 kpx redrawn, 0 kpx captured',
            't=15.200 frame ui 2.40 encode 1.10 gpu - interval 8.3 ms, 3 passes, 240 kpx redrawn, 0 kpx captured',
            't=15.300 frame ui 1.60 encode 0.80 gpu 0.50 interval 16.7 ms, 2 passes, 150 kpx redrawn, 0 kpx captured'
        ) | Set-Content -Path $tmpTrace
        $parsed = Parse-GlassTrace -Path $tmpTrace -WindowStartSec 15.0 -WindowEndSec 20.0
        if ($parsed.frame_count -ne 4 -or $parsed.window_frame_count -ne 3) {
            throw "Trace parse count failed: $($parsed | ConvertTo-Json -Compress)"
        }
        if ($parsed.first_frame_t_s -ne 0.412) { throw "first_frame_t_s mismatch: $($parsed.first_frame_t_s)" }
        if ($parsed.ui_p50_ms -ne 1.6) { throw "ui_p50_ms mismatch: $($parsed.ui_p50_ms)" }
        if ($parsed.cpu_frame_p50_ms -ne 2.4) { throw "cpu_frame_p50_ms mismatch: $($parsed.cpu_frame_p50_ms)" }
        if ($parsed.gpu_p50_ms -ne 0.4) { throw "gpu_p50_ms mismatch: $($parsed.gpu_p50_ms)" }
    } finally {
        Remove-Item $tmpTrace -ErrorAction SilentlyContinue
    }

    $tree = [BenchWin]::GetProcessTree($PID)
    if ($tree -notcontains $PID) { throw "GetProcessTree did not contain self PID $PID" }

    $blocked = $false
    try { Test-SafeIsolationPath (Join-Path $env:LOCALAPPDATA 'rustify\sub') } catch { $blocked = $true }
    if (-not $blocked) { throw "Isolation safety guard failed to block %LOCALAPPDATA%\rustify" }

    $blockedDur = $false
    try { Assert-RustifyDurationSafe -DurationSec 2400 } catch { $blockedDur = $true }
    if (-not $blockedDur) { throw "Rustify duration guard failed to block 2400s" }

    Write-Host "SelfTest PASSED (quantiles, RUST_GLASS_TRACE parser, process tree, safety guards)."
    exit 0
}

# ---------------------------------------------------------------------------
# Default public catalog (strictly public Spotify catalog items, zero personal data)
# ---------------------------------------------------------------------------
function Get-DefaultCatalog {
    return [ordered]@{
        # Long-track public album (Pink Floyd - The Dark Side of the Moon)
        play_uri = 'spotify:album:4LH4d3cOWNNsVw41Gqt2kv'
        # Large public playlist (override via -CatalogFile for a verified 2000+ track public playlist)
        large_playlist_uri = 'spotify:playlist:37i9dQZF1DXcBWIGoYBM5M'
        large_playlist_tracks = 0
        # 30 distinct public routes (no personal library/user playlists)
        browse_routes = @(
            '/',
            '/search',
            '/album/4LH4d3cOWNNsVw41Gqt2kv',
            '/album/2noRn2Aes5aoNVsU6iWThc',
            '/album/1DFixLWuPkv3KT3TnV35m3',
            '/artist/0OdUWJ0sBjDrqHygGUXeCF',
            '/artist/4tZwfgrHOc3mvqYlEYSvVi',
            '/artist/0k17h0D3J5VfsdmQ1iZtE9',
            '/artist/4Z8W4fKeB5YxbusRsdQVPb',
            '/artist/3WrFJ7ztbogyGnTHbHJFl2',
            '/playlist/37i9dQZF1DXcBWIGoYBM5M',
            '/playlist/37i9dQZF1DX4sWSpwq3LiO',
            '/playlist/37i9dQZF1DX0XUsuxWHRQd',
            '/playlist/37i9dQZF1DX4JAvHpjipBk',
            '/playlist/37i9dQZF1DWXRqgorJj26U',
            '/album/6dVIqQ8qmQ5GBnJ9shOYGE',
            '/album/0ETFjACtuP2ADo6LFhL6HN',
            '/album/1bt6q2SruMsBtcerNVtpZB',
            '/album/2guirTSEqLizK7j9i1MTTZ',
            '/album/4eLPsYPBmXABThSJ821sqY',
            '/artist/6olE6TJLqED3rqDCT0FyPh',
            '/artist/2YZyLoL8N0Wb9xBt1NhZWg',
            '/artist/08GQAI4eElDnROBrJRGE0X',
            '/artist/0kbYTNQb4Pb1rPbbaF0pT4',
            '/album/1weenld61qoidwYuZ1GESA',
            '/album/4m2880jivSbbyEGAKfITCa',
            '/album/3RQQmkQEvNCY4prGKE6oc5',
            '/album/7gsWAHLeT0w7es6FofOXk1',
            '/playlist/37i9dQZF1DXcF6B6QPhFDv',
            '/'
        )
    }
}

$catalog = Get-DefaultCatalog
if ($CatalogFile) {
    $loaded = Get-Content -Raw -Path $CatalogFile | ConvertFrom-Json
    if ($loaded.play_uri) { $catalog.play_uri = [string]$loaded.play_uri }
    if ($loaded.large_playlist_uri) { $catalog.large_playlist_uri = [string]$loaded.large_playlist_uri }
    if ($null -ne $loaded.large_playlist_tracks) { $catalog.large_playlist_tracks = [int]$loaded.large_playlist_tracks }
    if ($loaded.browse_routes) { $catalog.browse_routes = @($loaded.browse_routes | ForEach-Object { [string]$_ }) }
}

if ($Quick) {
    if (-not $PSBoundParameters.ContainsKey('IdleSec')) { $IdleSec = 60 }
    if (-not $PSBoundParameters.ContainsKey('PlaySec')) { $PlaySec = 60 }
    if (-not $PSBoundParameters.ContainsKey('BrowseSec')) { $BrowseSec = 300 }
    if (-not $PSBoundParameters.ContainsKey('MinSec')) { $MinSec = 60 }
}

# Enforce >= 10s per page during browsing (never hammer Spotify endpoints).
$browseIntervalSec = [math]::Max(10, [int][math]::Floor($BrowseSec / [math]::Max(1, $BrowsePages)))
$effectiveBrowseSec = $browseIntervalSec * $BrowsePages

# Resolve scenario list
$expandedScenarios = @()
foreach ($s in $Scenarios) {
    foreach ($part in ($s -split ',')) {
        $name = $part.Trim().ToLowerInvariant()
        if (-not $name) { continue }
        if ($name -eq 'suite') {
            $expandedScenarios += @('start', 'idle', 'play', 'page', 'resize', 'scroll', 'menu', 'browse', 'minimized', 'tray')
        } else {
            $expandedScenarios += $name
        }
    }
}
$validScenarios = @('start', 'idle', 'play', 'browse', 'minimized', 'tray', 'scroll', 'resize', 'menu', 'page')
foreach ($sc in $expandedScenarios) {
    if ($validScenarios -notcontains $sc) {
        throw "Unknown scenario '$sc'. Valid: $($validScenarios -join ', '), suite"
    }
}

# Default executable paths
if (-not $Exe) {
    switch ($Target) {
        'gravify'  { $Exe = Join-Path $env:LOCALAPPDATA 'GravifyLab\bench-root\bin\gravify.exe' }
        'rustify'  { $Exe = 'C:\Projects\gravify-ref\build\rustify-bench\target\release\Rustify.exe' }
        'official' { $Exe = Join-Path $env:LOCALAPPDATA 'GravifyLab\official\1.3.14.3042\Spotify.exe' }
    }
}

if ($Target -eq 'official') {
    if ($expandedScenarios -contains 'play') {
        throw "Official client 'play' is not measured: silence cannot be proven."
    }
    if (-not ('LabMute' -as [type])) {
        Add-Type -Path 'C:\Projects\gravify-ref\tools\LabMute.cs'
    }
    $officialTool = 'C:\Projects\gravify-ref\tools\lab-official.ps1'
    $officialDir = Join-Path $env:LOCALAPPDATA 'GravifyLab\official\1.3.14.3042'
    if (-not (Test-Path $officialTool)) { throw "Missing $officialTool" }
    $st = (& pwsh -NoProfile -File $officialTool status | Select-Object -Last 1).ToString().Trim()
    if ($st -ne '0') {
        throw "Isolated official client is already running (status=$st). Wait for its slot to be free."
    }
}

if (-not (Test-Path $Exe)) {
    throw "Target executable not found: $Exe"
}
$exeItem = Get-Item (Resolve-Path $Exe).Path
$exeHash = (Get-FileHash -Algorithm SHA256 -Path $exeItem.FullName).Hash.Substring(0, 12).ToLowerInvariant()

$benchRoot = Join-Path $env:LOCALAPPDATA 'GravifyLab\bench-root'
$stamp = Get-Date -Format 'yyyyMMdd-HHmmss'
if (-not $OutDir) {
    $OutDir = Join-Path $benchRoot "runs\$stamp-$Target"
}
Test-SafeIsolationPath $OutDir
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null

# Verify Rustify copied session when running signed in
if ($Target -eq 'rustify' -and -not $SignedOut) {
    if (-not $RustifySessionSource) {
        $RustifySessionSource = Join-Path $benchRoot 'session-copy\session.json'
    }
    Test-SafeIsolationPath $RustifySessionSource
    if (-not (Test-Path $RustifySessionSource)) {
        throw "Rustify copied session not found at '$RustifySessionSource'. Refresh with tools\session-refresh.ps1 and copy session.json there first."
    }
}

# ---------------------------------------------------------------------------
# Performance counters & host metadata
# ---------------------------------------------------------------------------
$isAdmin = [Security.Principal.WindowsPrincipal]::new([Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
$gpuMemCat = [Diagnostics.PerformanceCounterCategory]::new('GPU Process Memory')
$null = $gpuMemCat.ReadCategory()
$procCat = [Diagnostics.PerformanceCounterCategory]::new('Process')
$gpuEngCat = [Diagnostics.PerformanceCounterCategory]::new('GPU Engine')
$cpuTotalCounter = [Diagnostics.PerformanceCounter]::new('Processor', '% Processor Time', '_Total')
$null = $cpuTotalCounter.NextValue()

$osInfo = Get-CimInstance Win32_OperatingSystem | Select-Object Caption, Version, BuildNumber, TotalVisibleMemorySize
$cpuInfo = Get-CimInstance Win32_Processor | Select-Object -First 1 Name, NumberOfCores, NumberOfLogicalProcessors
$gpuInfo = Get-CimInstance Win32_VideoController | Where-Object { $_.Name -notlike '*Basic*' } | Select-Object Name, DriverVersion

function Get-HostBuildProcessCount {
    $names = @('cargo', 'rustc', 'ld', 'lld', 'ld.lld', 'link', 'cl', 'msbuild', 'sccache')
    return (Get-Process -Name $names -ErrorAction SilentlyContinue | Measure-Object).Count
}

function Get-BusiestGpuPct {
    param($Before, $After)
    if (-not $Before -or -not $After) { return 0.0 }
    $totals = @{}
    foreach ($key in $After.Keys) {
        if ($Before.Contains($key)) {
            $engine = $key -replace '^pid_\d+_', ''
            $val = [Diagnostics.CounterSample]::Calculate($Before[$key].Sample, $After[$key].Sample)
            if ($totals.ContainsKey($engine)) { $totals[$engine] += $val } else { $totals[$engine] = $val }
        }
    }
    if ($totals.Count -eq 0) { return 0.0 }
    return [math]::Round([math]::Min(100.0, ($totals.Values | Measure-Object -Maximum).Maximum), 1)
}

function Sample-ProcessTree {
    param(
        [int]$RootPid,
        [int[]]$ExplicitPids = @(),
        [hashtable]$PrevCpuByPid,
        [ref]$ExitedCpuSec,
        $PrevGpuEng
    )
    $pids = if ($ExplicitPids.Count -gt 0) { $ExplicitPids } else { [BenchWin]::GetProcessTree($RootPid) }
    $pidSet = [System.Collections.Generic.HashSet[int]]::new()
    foreach ($p in $pids) { [void]$pidSet.Add($p) }

    # Account for CPU time of child processes that exited since the previous sample
    foreach ($oldPid in @($PrevCpuByPid.Keys)) {
        if (-not $pidSet.Contains($oldPid)) {
            $ExitedCpuSec.Value += $PrevCpuByPid[$oldPid]
            $PrevCpuByPid.Remove($oldPid)
        }
    }

    $priv = 0L
    $ws = 0L
    $liveCpu = 0.0
    $threads = 0
    $handles = 0
    $liveCount = 0

    foreach ($p in $pids) {
        try {
            $pr = [Diagnostics.Process]::GetProcessById($p)
            $priv += $pr.PrivateMemorySize64
            $ws += $pr.WorkingSet64
            $c = $pr.TotalProcessorTime.TotalSeconds
            $liveCpu += $c
            $PrevCpuByPid[$p] = $c
            $threads += $pr.Threads.Count
            $handles += $pr.HandleCount
            $liveCount++
            $pr.Dispose()
        } catch {
            # Process exited between snapshot and query
        }
    }

    # Private Working Set across process tree
    $privWs = 0L
    try {
        $pCat = $procCat.ReadCategory()
        $idMap = $pCat['id process']
        $pwsMap = $pCat['working set - private']
        foreach ($inst in $idMap.Keys) {
            $pidVal = [int]$idMap[$inst].RawValue
            if ($pidSet.Contains($pidVal) -and $pwsMap.Contains($inst)) {
                $privWs += $pwsMap[$inst].RawValue
            }
        }
    } catch { }

    # GPU Process Memory across process tree
    $gpuCommitted = 0L
    $gpuDedicated = 0L
    $gpuShared = 0L
    try {
        $gCat = $gpuMemCat.ReadCategory()
        $gComm = $gCat['total committed']
        $gDed = $gCat['dedicated usage']
        $gShr = $gCat['shared usage']
        foreach ($inst in $gComm.Keys) {
            if ($inst -match '^pid_(\d+)_') {
                $pidVal = [int]$Matches[1]
                if ($pidSet.Contains($pidVal)) {
                    $gpuCommitted += $gComm[$inst].RawValue
                    if ($gDed.Contains($inst)) { $gpuDedicated += $gDed[$inst].RawValue }
                    if ($gShr.Contains($inst)) { $gpuShared += $gShr[$inst].RawValue }
                }
            }
        }
    } catch { }

    # Window & focus inspection (enforce WS_EX_NOACTIVATE on all windows in the tree)
    [void][BenchWin]::ApplyNoActivateTree($pids)
    $hwnd = [BenchWin]::FindMainWindow($pids, $true)
    $vis = ($hwnd -ne [IntPtr]::Zero)
    if (-not $vis) {
        $hwnd = [BenchWin]::FindMainWindow($pids, $false)
    }
    $sz = [BenchWin]::GetWindowSize($hwnd)
    $isMin = if ($hwnd -ne [IntPtr]::Zero) { [BenchWin]::IsIconic($hwnd) } else { $false }
    $noActStyle = if ($hwnd -ne [IntPtr]::Zero) { [BenchWin]::HasNoActivateStyle($hwnd) } else { $false }
    $fgPid = [BenchWin]::GetForegroundPid()
    $tookFocus = $pidSet.Contains($fgPid)

    $sysCpu = [math]::Round($cpuTotalCounter.NextValue(), 1)
    $curGpuEng = $null
    try { $curGpuEng = $gpuEngCat.ReadCategory()['utilization percentage'] } catch { }
    $sysGpu = Get-BusiestGpuPct -Before $PrevGpuEng -After $curGpuEng
    $buildProcs = Get-HostBuildProcessCount

    return [pscustomobject]@{
        Pids = $pids
        Hwnd = $hwnd
        ProcCount = $liveCount
        PrivateBytes = $priv
        WorkingSetBytes = $ws
        PrivateWsBytes = $privWs
        CpuTimeSec = [math]::Round($liveCpu + $ExitedCpuSec.Value, 4)
        Threads = $threads
        Handles = $handles
        GpuCommittedBytes = $gpuCommitted
        GpuDedicatedBytes = $gpuDedicated
        GpuSharedBytes = $gpuShared
        WinW = $sz[0]
        WinH = $sz[1]
        WinVisible = $vis
        WinMinimized = $isMin
        NoActivateStyle = $noActStyle
        TookFocus = $tookFocus
        SysCpuPct = $sysCpu
        SysGpuPct = $sysGpu
        BuildProcs = $buildProcs
        GpuEngSample = $curGpuEng
    }
}

# ---------------------------------------------------------------------------
# Scenario definition (script lines + host window actions + active time window)
# ---------------------------------------------------------------------------
function Build-ScenarioPlan {
    param([string]$ScenarioName)

    $scriptLines = [System.Collections.Generic.List[string]]::new()
    $hostActions = [System.Collections.Generic.List[hashtable]]::new()
    $totalSec = 0
    $activeStart = $WarmupSec
    $activeEnd = $WarmupSec
    $note = ''

    switch ($ScenarioName) {
        'start' {
            $totalSec = $StartSec
            $activeStart = 0
            $activeEnd = $StartSec
            $scriptLines.Add('2 look')
            $scriptLines.Add('5 look')
            $scriptLines.Add('10 look')
            $note = 'Fresh process start on Home; measures time to first rendered frame and settled startup footprint.'
        }
        'idle' {
            $totalSec = $WarmupSec + $IdleSec
            $activeStart = $WarmupSec
            $activeEnd = $totalSec
            $scriptLines.Add("$WarmupSec look")
            $scriptLines.Add("$($totalSec - 2) look")
            $note = "Idle on Home for ${IdleSec}s after ${WarmupSec}s settle."
        }
        'play' {
            $totalSec = $WarmupSec + $PlaySec
            $activeStart = $WarmupSec
            $activeEnd = $totalSec
            $scriptLines.Add("$WarmupSec play $($catalog.play_uri)")
            $scriptLines.Add("$($WarmupSec + 6) look")
            $scriptLines.Add("$($WarmupSec + [int]($PlaySec / 2)) look")
            $scriptLines.Add("$($totalSec - 3) look")
            $note = "Silent playback of public album ($($catalog.play_uri)) for ${PlaySec}s."
        }
        'page' {
            $routes = @('/album/4LH4d3cOWNNsVw41Gqt2kv', '/artist/0k17h0D3J5VfsdmQ1iZtE9', '/playlist/37i9dQZF1DXcBWIGoYBM5M', '/search', '/')
            $step = 10
            $t = $WarmupSec
            foreach ($r in $routes) {
                $scriptLines.Add("$t go $r")
                $scriptLines.Add("$($t + 4) look")
                $t += $step
            }
            $totalSec = [math]::Max($PageSec, $t + 4)
            $activeStart = $WarmupSec
            $activeEnd = $totalSec
            $note = "Page changes across $($routes.Count) public routes, ${step}s apart."
        }
        'browse' {
            $routes = @($catalog.browse_routes)
            $count = [math]::Min($BrowsePages, $routes.Count)
            $t = $WarmupSec
            for ($i = 0; $i -lt $count; $i++) {
                $r = $routes[$i]
                $scriptLines.Add("$t go $r")
                if ($i % 5 -eq 0 -or $i -eq ($count - 1)) {
                    $scriptLines.Add("$($t + 4) look")
                }
                $t += $browseIntervalSec
            }
            $totalSec = $t + 5
            $activeStart = $WarmupSec
            $activeEnd = $totalSec
            $note = "Browsing $count public pages, ${browseIntervalSec}s between navigations (~${effectiveBrowseSec}s total)."
        }
        'resize' {
            $sizes = @(
                @($Width, $Height),
                @(1920, 1080),
                @(1280, 800),
                @(1600, 900),
                @($Width, $Height),
                @(1440, 900),
                @($Width, $Height)
            )
            $t = $WarmupSec
            foreach ($pair in $sizes) {
                $hostActions.Add(@{ At = $t; Kind = 'resize'; W = $pair[0]; H = $pair[1] })
                $t += 4
            }
            $totalSec = [math]::Max($ResizeSec, $t + 4)
            $activeStart = $WarmupSec
            $activeEnd = $totalSec
            $scriptLines.Add("$WarmupSec look")
            $scriptLines.Add("$($totalSec - 2) look")
            $note = "Programmatic SetWindowPos(SWP_NOACTIVATE) resize sequence across $($sizes.Count) sizes without focus."
        }
        'minimized' {
            $totalSec = $WarmupSec + $MinSec
            $activeStart = $WarmupSec
            $activeEnd = $totalSec
            $hostActions.Add(@{ At = $WarmupSec; Kind = 'minimize' })
            $scriptLines.Add("$($WarmupSec - 1) look")
            $note = "Minimized via ShowWindow(SW_SHOWMINNOACTIVE) for ${MinSec}s (rest timer is 20s in rust-glass)."
        }
        'tray' {
            $totalSec = $WarmupSec + $MinSec
            $activeStart = $WarmupSec
            $activeEnd = $totalSec
            $scriptLines.Add("$($WarmupSec - 1) look")
            $scriptLines.Add("$WarmupSec hide")
            if ($Target -eq 'rustify') {
                # rustify-bench shows via SW_SHOWNOACTIVATE so winit thinks the window is hidden;
                # ensure Win32 SW_HIDE hides the HWND so rust-glass enters tray sleep after 4s.
                $hostActions.Add(@{ At = $WarmupSec; Kind = 'hide' })
            }
            $note = "Hidden to tray via script 'hide' for ${MinSec}s (sleep timer is 4s in rust-glass). Closed without calling 'show' to guarantee zero focus steal."
        }
        'scroll' {
            $plPath = $catalog.large_playlist_uri -replace '^spotify:playlist:', '/playlist/'
            $scriptLines.Add("4 go $plPath")
            $scriptLines.Add("$WarmupSec look")
            # Emit scroll steps (supported by rustify-bench; ignored by gravify 08:50 binary unless extended)
            for ($i = 0; $i -lt 20; $i++) {
                $at = $WarmupSec + 2 + $i
                $scriptLines.Add("$at scroll 600")
            }
            $totalSec = [math]::Max($ScrollSec, $WarmupSec + 26)
            $activeStart = $WarmupSec + 2
            $activeEnd = $WarmupSec + 24
            $scriptLines.Add("$($totalSec - 2) look")
            $note = "Opens public playlist ($($catalog.large_playlist_uri), tracks=$($catalog.large_playlist_tracks)) and emits 20 scripted scroll steps."
        }
        'menu' {
            $t = $WarmupSec
            for ($i = 0; $i -lt 6; $i++) {
                if ($Target -eq 'gravify') {
                    # gravify intercepts WM_SYSCOMMAND(SC_KEYMENU, 0) in window_frame without activating.
                    $hostActions.Add(@{ At = $t; Kind = 'toggle-menu' })
                    $hostActions.Add(@{ At = $t + 2; Kind = 'toggle-menu' })
                } else {
                    $scriptLines.Add("$t menu-open")
                    $scriptLines.Add("$($t + 2) menu-close")
                }
                $t += 4
            }
            $totalSec = [math]::Max($MenuSec, $t + 4)
            $activeStart = $WarmupSec
            $activeEnd = $t
            $scriptLines.Add("$($totalSec - 2) look")
            $note = "Opens and closes a menu 6 times without focus or desktop input."
        }
    }

    return [ordered]@{
        Name = $ScenarioName
        TotalSec = $totalSec
        ActiveStartSec = $activeStart
        ActiveEndSec = $activeEnd
        ScriptLines = $scriptLines.ToArray()
        HostActions = $hostActions.ToArray()
        Note = $note
    }
}

# ---------------------------------------------------------------------------
# Execute a single run of a scenario
# ---------------------------------------------------------------------------
function Invoke-SingleRun {
    param(
        [hashtable]$Plan,
        [int]$RunIndex
    )
    if ($Target -eq 'rustify') {
        Assert-RustifyDurationSafe -DurationSec $Plan.TotalSec -AllowLong:$AllowLongRustify
    }

    $runDir = Join-Path $OutDir "$($Plan.Name)-run$RunIndex"
    Test-SafeIsolationPath $runDir
    New-Item -ItemType Directory -Force -Path $runDir | Out-Null

    $scriptFile = Join-Path $runDir 'script.txt'
    $traceFile = Join-Path $runDir 'frames.log'
    $csvFile = Join-Path $runDir 'samples.csv'
    $outFile = Join-Path $runDir 'stdout.txt'
    $errFile = Join-Path $runDir 'stderr.txt'

    $Plan.ScriptLines | Set-Content -Path $scriptFile -Encoding UTF8

    $psi = [Diagnostics.ProcessStartInfo]::new($exeItem.FullName)
    $psi.UseShellExecute = $false
    $psi.RedirectStandardOutput = $true
    $psi.RedirectStandardError = $true
    $psi.WorkingDirectory = $runDir

    # Enable frame trace log for rust-glass apps
    $psi.Environment['RUST_GLASS_TRACE'] = $traceFile
    $psi.Environment['WGPU_POWER_PREF'] = 'high'

    if ($Target -eq 'gravify') {
        $dataDir = Join-Path $runDir 'data'
        New-Item -ItemType Directory -Force -Path $dataDir | Out-Null
        # Pre-seed 2560x1440 window placement & muted audio in isolated GRAVIFY_LAB data dir
        $settingsObj = [ordered]@{
            version = 1
            window = [ordered]@{
                x = 0; y = 0; width = $Width; height = $Height; maximized = $false
            }
            volume = 0.0
            muted = $true
        }
        ($settingsObj | ConvertTo-Json -Depth 5) | Set-Content -Path (Join-Path $dataDir 'settings.json') -Encoding UTF8
        $psi.Environment['GRAVIFY_LAB'] = $dataDir
        $psi.Environment['GRAVIFY_LAB_ASIDE'] = '1'
        $psi.Environment['GRAVIFY_LAB_SCRIPT'] = $scriptFile
        if ($SignedOut) {
            $null = $psi.Environment.Remove('GRAVIFY_LAB_SESSION')
        } else {
            $psi.Environment['GRAVIFY_LAB_SESSION'] = Join-Path $env:LOCALAPPDATA 'GravifyLab\session-root\rustify'
        }
    } elseif ($Target -eq 'rustify') {
        $localApp = Join-Path $runDir 'localappdata'
        $rustifyData = Join-Path $localApp 'rustify'
        Test-SafeIsolationPath $rustifyData
        New-Item -ItemType Directory -Force -Path $rustifyData | Out-Null

        if (-not $SignedOut) {
            Copy-Item -Force -Path $RustifySessionSource -Destination (Join-Path $rustifyData 'session.json')
        } else {
            Set-Content -Path (Join-Path $rustifyData 'signed-out') -Value '' -NoNewline
        }
        # Pre-seed Spotify skin & zero volume so Rustify opens straight to Home silently
        '{"skin":"Spotify","no_connect":true}' | Set-Content -Path (Join-Path $rustifyData 'interface.json') -Encoding UTF8
        '{"volume":0.0}' | Set-Content -Path (Join-Path $rustifyData 'preferences.json') -Encoding UTF8

        $psi.Environment['LOCALAPPDATA'] = $localApp
        $psi.Environment['RUSTIFY_BENCH'] = '1'
        $psi.Environment['RUSTIFY_BENCH_NO_REFRESH'] = '1'
        $psi.Environment['RUSTIFY_BENCH_SCRIPT'] = $scriptFile
        $psi.Environment['RUSTIFY_BENCH_SIZE'] = "${Width}x${Height}"
    }

    Write-Host ("[{0}] {1} run {2}/{3} ({4}s, {5}x{6})..." -f $Target, $Plan.Name, $RunIndex, $Runs, $Plan.TotalSec, $Width, $Height)

    $proc = [Diagnostics.Process]::new()
    $proc.StartInfo = $psi
    $outTask = $null
    $errTask = $null

    $sw = [Diagnostics.Stopwatch]::StartNew()
    if (-not $proc.Start()) {
        throw "Failed to start $($exeItem.FullName)"
    }
    $outTask = $proc.StandardOutput.ReadToEndAsync()
    $errTask = $proc.StandardError.ReadToEndAsync()

    $samples = [System.Collections.Generic.List[object]]::new()
    $prevCpuByPid = @{}
    $exitedCpu = 0.0
    $prevTotalCpu = 0.0
    $prevGpuEng = $null
    try { $prevGpuEng = $gpuEngCat.ReadCategory()['utilization percentage'] } catch { }
    $null = $cpuTotalCounter.NextValue()

    $sizedOnce = $false
    $mainHwnd = [IntPtr]::Zero
    $firstVisibleSec = $null
    $firstTraceWallSec = $null
    $hostActionDone = @{}
    $anyFocusTaken = $false
    $exitedEarly = $false
    $exitCode = $null

    try {
        for ($sec = 1; $sec -le $Plan.TotalSec; $sec++) {
            $targetMs = $sec * 1000
            # During startup (first 5s), stamp WS_EX_NOACTIVATE every 50ms as soon as any window is created.
            if ($sec -le 5) {
                while ($sw.ElapsedMilliseconds -lt $targetMs -and -not $proc.HasExited) {
                    $earlyTree = [BenchWin]::GetProcessTree($proc.Id)
                    [void][BenchWin]::ApplyNoActivateTree($earlyTree)
                    $rem = [int]($targetMs - $sw.ElapsedMilliseconds)
                    if ($rem -gt 0) { Start-Sleep -Milliseconds ([math]::Min(50, $rem)) }
                }
            } else {
                $waitMs = [int]($targetMs - $sw.ElapsedMilliseconds)
                if ($waitMs -gt 0) {
                    Start-Sleep -Milliseconds $waitMs
                }
            }

            if ($proc.HasExited) {
                $exitedEarly = $true
                $exitCode = $proc.ExitCode
                break
            }

            $snap = Sample-ProcessTree -RootPid $proc.Id -PrevCpuByPid $prevCpuByPid -ExitedCpuSec ([ref]$exitedCpu) -PrevGpuEng $prevGpuEng
            $prevGpuEng = $snap.GpuEngSample
            $elapsedSec = [math]::Round($sw.Elapsed.TotalSeconds, 3)

            if ($snap.WinVisible -and $snap.Hwnd -ne [IntPtr]::Zero -and $snap.WinW -ge 300 -and $snap.WinH -ge 200) {
                if ($mainHwnd -eq [IntPtr]::Zero) { $mainHwnd = $snap.Hwnd }
                if ($null -eq $firstVisibleSec) { $firstVisibleSec = $elapsedSec }
            }
            if ($null -eq $firstTraceWallSec -and (Test-Path $traceFile) -and (Get-Item $traceFile).Length -gt 0) {
                $firstTraceWallSec = $elapsedSec
            }

            # Ensure 2560x1440 without activating as soon as the real main window appears
            if (-not $sizedOnce -and $mainHwnd -ne [IntPtr]::Zero -and $snap.WinVisible) {
                if ($snap.WinW -ne $Width -or $snap.WinH -ne $Height) {
                    [void][BenchWin]::ResizeNoActivate($mainHwnd, $Width, $Height)
                    $szNow = [BenchWin]::GetWindowSize($mainHwnd)
                    $snap.WinW = $szNow[0]
                    $snap.WinH = $szNow[1]
                }
                $sizedOnce = $true
            }

            # Execute any scheduled host window actions (resize/minimize/menu, always without focus)
            $actionHwnd = if ($mainHwnd -ne [IntPtr]::Zero -and [BenchWin]::IsWindow($mainHwnd)) { $mainHwnd } else { $snap.Hwnd }
            for ($ai = 0; $ai -lt $Plan.HostActions.Count; $ai++) {
                if ($hostActionDone.ContainsKey($ai)) { continue }
                $act = $Plan.HostActions[$ai]
                if ($sec -ge $act.At -and $actionHwnd -ne [IntPtr]::Zero) {
                    if ($act.Kind -eq 'resize') {
                        [void][BenchWin]::ResizeNoActivate($actionHwnd, $act.W, $act.H)
                    } elseif ($act.Kind -eq 'minimize') {
                        [void][BenchWin]::MinimizeNoActivate($actionHwnd)
                    } elseif ($act.Kind -eq 'hide') {
                        [void][BenchWin]::HideNoActivate($actionHwnd)
                    } elseif ($act.Kind -eq 'toggle-menu') {
                        [void][BenchWin]::ToggleAppMenuNoActivate($actionHwnd)
                    }
                    $hostActionDone[$ai] = $true
                }
            }

            if ($snap.TookFocus) {
                $anyFocusTaken = $true
            }

            $deltaCpu = [math]::Max(0.0, $snap.CpuTimeSec - $prevTotalCpu)
            $prevTotalCpu = $snap.CpuTimeSec
            $procCpuPct = [math]::Round($deltaCpu * 100.0, 2)

            $stage = if ($sec -lt $Plan.ActiveStartSec) { 'warmup' } elseif ($sec -le $Plan.ActiveEndSec) { $Plan.Name } else { 'cooldown' }

            $samples.Add([pscustomobject]@{
                t_s = $elapsedSec
                sec = $sec
                stage = $stage
                proc_count = $snap.ProcCount
                private_bytes = $snap.PrivateBytes
                working_set_bytes = $snap.WorkingSetBytes
                private_ws_bytes = $snap.PrivateWsBytes
                cpu_time_s = $snap.CpuTimeSec
                cpu_pct = $procCpuPct
                threads = $snap.Threads
                handles = $snap.Handles
                gpu_committed_bytes = $snap.GpuCommittedBytes
                gpu_dedicated_bytes = $snap.GpuDedicatedBytes
                gpu_shared_bytes = $snap.GpuSharedBytes
                win_w = $snap.WinW
                win_h = $snap.WinH
                win_visible = [int]$snap.WinVisible
                win_minimized = [int]$snap.WinMinimized
                no_activate = [int]$snap.NoActivateStyle
                took_focus = [int]$snap.TookFocus
                sys_cpu_pct = $snap.SysCpuPct
                sys_gpu_pct = $snap.SysGpuPct
                build_procs = $snap.BuildProcs
            })
        }
        # End-of-run read-only local silence verification via CDP + WASAPI LabMute before stopping
        if ($cdpReady) {
            $chkEnd = Invoke-OfficialCdpEval -Js '(() => { const media = [...document.querySelectorAll("audio,video")].some(m => !m.paused && !m.muted); return JSON.stringify({ media }); })()'
            $actionLogs.Add("end silence-check exit=$($chkEnd.ExitCode) out=$($chkEnd.Output)")
            if ($chkEnd.ExitCode -eq 0 -and $chkEnd.Output -match '"media":true') {
                throw "ABORT: isolated official client reported active local media element at end of run ($($chkEnd.Output))."
            }
        }
    } finally {
        # Graceful WM_CLOSE to any HWND (including hidden tray windows) without taking focus
        if (-not $proc.HasExited) {
            $hwnd = if ($mainHwnd -ne [IntPtr]::Zero -and [BenchWin]::IsWindow($mainHwnd)) { $mainHwnd } else { [IntPtr]::Zero }
            if ($hwnd -eq [IntPtr]::Zero) {
                $tree = [BenchWin]::GetProcessTree($proc.Id)
                $hwnd = [BenchWin]::FindMainWindow($tree, $true)
                if ($hwnd -eq [IntPtr]::Zero) {
                    $hwnd = [BenchWin]::FindMainWindow($tree, $false)
                }
            }
            $closedOk = $false
            if ($hwnd -ne [IntPtr]::Zero) {
                $closedOk = [BenchWin]::CloseWindow($hwnd)
            }
            if (-not $proc.WaitForExit(15000)) {
                Write-Warning ("[{0}] {1} run {2} did not exit within 15s after WM_CLOSE (hwnd={3}, post={4}); terminating process tree." -f $Target, $Plan.Name, $RunIndex, $hwnd, $closedOk)
                # Only kill processes in the spawned process tree
                foreach ($kidPid in ([BenchWin]::GetProcessTree($proc.Id) | Sort-Object -Descending)) {
                    try { Stop-Process -Id $kidPid -Force -ErrorAction SilentlyContinue } catch { }
                }
                $null = $proc.WaitForExit(3000)
            }
        }
        if ($null -eq $exitCode -and $proc.HasExited) {
            $exitCode = $proc.ExitCode
        }
        try {
            if ($outTask) { [void]$outTask.Wait(2000); $outTask.Result | Set-Content -Path $outFile -Encoding UTF8 }
            if ($errTask) { [void]$errTask.Wait(2000); $errTask.Result | Set-Content -Path $errFile -Encoding UTF8 }
        } catch { }
        $proc.Dispose()
    }

    $samples | Export-Csv -Path $csvFile

    # Compute steady/active-window statistics
    $active = @($samples | Where-Object { $_.stage -eq $Plan.Name })
    if ($active.Count -eq 0) { $active = @($samples) }
    $tailCount = [math]::Max(1, [math]::Min(10, $active.Count))
    $tail = @($active | Select-Object -Last $tailCount)

    $traceAll = Parse-GlassTrace -Path $traceFile
    $traceActive = Parse-GlassTrace -Path $traceFile -WindowStartSec $Plan.ActiveStartSec -WindowEndSec $Plan.ActiveEndSec

    $stderrLines = if (Test-Path $errFile) { (Get-Content $errFile | Where-Object { $_.Trim() -ne '' } | Measure-Object).Count } else { 0 }
    $stdoutText = if (Test-Path $outFile) { Get-Content $outFile } else { @() }

    # Detect first usable marker from stdout ('look' line or explicit 'FIRST_USABLE')
    $firstLookSec = $null
    foreach ($ln in $stdoutText) {
        if ($ln -match '^FIRST_USABLE\s+([0-9.]+)') {
            $firstLookSec = [double]::Parse($Matches[1], [Globalization.CultureInfo]::InvariantCulture)
            break
        }
    }

    $activeCpuSec = if ($active.Count -ge 2) {
        [math]::Round(($active[-1].cpu_time_s - $active[0].cpu_time_s), 3)
    } elseif ($active.Count -eq 1) {
        [math]::Round($active[0].cpu_time_s, 3)
    } else { 0.0 }
    $activeDur = [math]::Max(1.0, ($active.Count - 1))
    $avgCpuPct = [math]::Round(($activeCpuSec / $activeDur) * 100.0, 2)

    $winSamples = @($samples | Where-Object { $_.win_visible -eq 1 -and $_.win_w -gt 0 })
    $observedWin = if ($winSamples.Count -gt 0) { "$($winSamples[0].win_w)x$($winSamples[0].win_h)" } else { '0x0' }

    $runSummary = [ordered]@{
        scenario = $Plan.Name
        run = $RunIndex
        exit_code = $exitCode
        exited_early = $exitedEarly
        took_focus = $anyFocusTaken
        observed_window = $observedWin
        first_visible_s = $firstVisibleSec
        first_trace_wall_s = $firstTraceWallSec
        first_frame_t_s = $traceAll.first_frame_t_s
        first_usable_s = if ($null -ne $firstLookSec) { $firstLookSec } else { $traceAll.settled_frame_t_s }
        stderr_lines = $stderrLines
        samples_count = $samples.Count
        # End-of-scenario (median of final <=10s) and peak across active window (MiB)
        private_mib_end = [math]::Round((Get-Median ($tail | ForEach-Object { $_.private_bytes / 1MB })), 2)
        private_mib_peak = [math]::Round((($active | Measure-Object -Property private_bytes -Maximum).Maximum / 1MB), 2)
        ws_mib_end = [math]::Round((Get-Median ($tail | ForEach-Object { $_.working_set_bytes / 1MB })), 2)
        ws_mib_peak = [math]::Round((($active | Measure-Object -Property working_set_bytes -Maximum).Maximum / 1MB), 2)
        private_ws_mib_end = [math]::Round((Get-Median ($tail | ForEach-Object { $_.private_ws_bytes / 1MB })), 2)
        gpu_committed_mib_end = [math]::Round((Get-Median ($tail | ForEach-Object { $_.gpu_committed_bytes / 1MB })), 2)
        gpu_committed_mib_peak = [math]::Round((($active | Measure-Object -Property gpu_committed_bytes -Maximum).Maximum / 1MB), 2)
        gpu_dedicated_mib_end = [math]::Round((Get-Median ($tail | ForEach-Object { $_.gpu_dedicated_bytes / 1MB })), 2)
        gpu_shared_mib_end = [math]::Round((Get-Median ($tail | ForEach-Object { $_.gpu_shared_bytes / 1MB })), 2)
        cpu_time_total_s = if ($samples.Count) { $samples[-1].cpu_time_s } else { 0.0 }
        cpu_time_active_s = $activeCpuSec
        cpu_avg_pct = $avgCpuPct
        threads_end = [int](Get-Median ($tail | ForEach-Object { [double]$_.threads }))
        threads_peak = [int](($active | Measure-Object -Property threads -Maximum).Maximum)
        handles_end = [int](Get-Median ($tail | ForEach-Object { [double]$_.handles }))
        handles_peak = [int](($active | Measure-Object -Property handles -Maximum).Maximum)
        proc_count_max = [int](($active | Measure-Object -Property proc_count -Maximum).Maximum)
        sys_cpu_median_pct = Get-Median ($active | ForEach-Object { [double]$_.sys_cpu_pct })
        sys_gpu_median_pct = Get-Median ($active | ForEach-Object { [double]$_.sys_gpu_pct })
        build_procs_max = [int](($samples | Measure-Object -Property build_procs -Maximum).Maximum)
        frames_total = $traceAll.frame_count
        frames_active = $traceActive.window_frame_count
        ui_p50_ms = $traceActive.ui_p50_ms
        ui_p95_ms = $traceActive.ui_p95_ms
        ui_p99_ms = $traceActive.ui_p99_ms
        encode_p50_ms = $traceActive.encode_p50_ms
        encode_p95_ms = $traceActive.encode_p95_ms
        encode_p99_ms = $traceActive.encode_p99_ms
        cpu_frame_p50_ms = $traceActive.cpu_frame_p50_ms
        cpu_frame_p95_ms = $traceActive.cpu_frame_p95_ms
        cpu_frame_p99_ms = $traceActive.cpu_frame_p99_ms
        gpu_frame_p50_ms = $traceActive.gpu_p50_ms
        gpu_frame_p95_ms = $traceActive.gpu_p95_ms
        gpu_frame_p99_ms = $traceActive.gpu_p99_ms
        interval_p50_ms = $traceActive.interval_p50_ms
        interval_p95_ms = $traceActive.interval_p95_ms
        interval_p99_ms = $traceActive.interval_p99_ms
        run_dir = $runDir
    }

    ($runSummary | ConvertTo-Json -Depth 5) | Set-Content -Path (Join-Path $runDir 'run-summary.json') -Encoding UTF8

    $focusTag = if ($anyFocusTaken) { ' FOCUS-STOLEN!' } else { '' }
    Write-Host ("  -> end Priv={0} MiB, WS={1} MiB, PrivWS={2} MiB, GPU={3} MiB, CPU={4}s ({5}%), Thr={6}, Hnd={7}, Frames={8}, UI p50/p99={9}/{10} ms, HostCPU={11}% BuildProcs={12}{13}" -f `
        $runSummary.private_mib_end, $runSummary.ws_mib_end, $runSummary.private_ws_mib_end, $runSummary.gpu_committed_mib_end, `
        $runSummary.cpu_time_active_s, $runSummary.cpu_avg_pct, $runSummary.threads_end, $runSummary.handles_end, `
        $runSummary.frames_active, $runSummary.ui_p50_ms, $runSummary.ui_p99_ms, `
        $runSummary.sys_cpu_median_pct, $runSummary.build_procs_max, $focusTag)

    return $runSummary
}

# ---------------------------------------------------------------------------
# Stage C: Isolated official Spotify client (via lab-official.ps1 + LabMute.cs)
# ---------------------------------------------------------------------------
function Get-OfficialLabPids {
    param([string]$OfficialDir)
    $all = @(Get-CimInstance Win32_Process -Filter "Name='Spotify.exe'" -ErrorAction SilentlyContinue |
        Where-Object { $_.ExecutablePath -and $_.ExecutablePath.StartsWith("$OfficialDir\", [StringComparison]::OrdinalIgnoreCase) })
    if ($all.Count -eq 0) { return @{ RootPid = 0; Pids = @() } }
    $root = $all | Where-Object { $_.CommandLine -and $_.CommandLine -like '*--mu=gravifylab*' } | Select-Object -First 1
    if (-not $root) {
        # Never touch any Spotify process without --mu=gravifylab verified in the isolated directory.
        return @{ RootPid = 0; Pids = @() }
    }
    $set = [System.Collections.Generic.HashSet[int]]::new()
    foreach ($p in $all) { [void]$set.Add([int]$p.ProcessId) }
    foreach ($kid in [BenchWin]::GetProcessTree([int]$root.ProcessId)) {
        try {
            $pr = [Diagnostics.Process]::GetProcessById($kid)
            $fn = $pr.MainModule.FileName
            $pr.Dispose()
            if ($fn -and $fn.StartsWith("$OfficialDir\", [StringComparison]::OrdinalIgnoreCase)) {
                [void]$set.Add($kid)
            }
        } catch {
            [void]$set.Add($kid)
        }
    }
    return @{ RootPid = [int]$root.ProcessId; Pids = @($set) }
}

function Invoke-OfficialCdpEval {
    param([string]$Js)
    $out = & node 'C:\Projects\gravify-ref\tools\cdp.mjs' 9333 'xpui.app.spotify.com' eval $Js 2>&1
    return [pscustomobject]@{ ExitCode = $LASTEXITCODE; Output = ($out -join "`n").Trim() }
}

function Invoke-OfficialRun {
    param(
        [hashtable]$Plan,
        [int]$RunIndex
    )
    if ($Plan.Name -eq 'play') {
        throw "Official client 'play' is not measured: silence cannot be proven."
    }

    $officialTool = 'C:\Projects\gravify-ref\tools\lab-official.ps1'
    $officialDir = Join-Path $env:LOCALAPPDATA 'GravifyLab\official\1.3.14.3042'

    $stBefore = (& pwsh -NoProfile -File $officialTool status | Select-Object -Last 1).ToString().Trim()
    if ($stBefore -ne '0') {
        throw "Isolated official client already running before $($Plan.Name) run $RunIndex (status=$stBefore)."
    }

    $runDir = Join-Path $OutDir "$($Plan.Name)-run$RunIndex"
    Test-SafeIsolationPath $runDir
    New-Item -ItemType Directory -Force -Path $runDir | Out-Null
    $csvFile = Join-Path $runDir 'samples.csv'
    $logFile = Join-Path $runDir 'official-actions.log'
    $actionLogs = [System.Collections.Generic.List[string]]::new()

    # Official client takes ~12s in lab-official.ps1 start (includes 12x Repair-Registry).
    $startWait = [math]::Max(18, $WarmupSec)
    $totalSec = switch ($Plan.Name) {
        'start'     { [math]::Max(20, $StartSec) }
        'idle'      { $startWait + $IdleSec }
        'page'      { $startWait + 54 }
        'resize'    { $startWait + 32 }
        'menu'      { $startWait + 28 }
        'minimized' { $startWait + $MinSec }
        'tray'      { $startWait + $MinSec }
        default     { $startWait + 30 }
    }
    $activeStart = if ($Plan.Name -eq 'start') { 0 } else { $startWait }
    $activeEnd = $totalSec

    Write-Host ("[official] {0} run {1}/{2} ({3}s, {4}x{5}, --remote-debugging-port=9333)..." -f $Plan.Name, $RunIndex, $Runs, $totalSec, $Width, $Height)

    # Start ONLY via lab-official.ps1 start (minimized, never -Visible).
    $launcher = Start-Process -FilePath 'pwsh' -ArgumentList @('-NoProfile', '-File', $officialTool, 'start') -PassThru -WindowStyle Hidden
    $sw = [Diagnostics.Stopwatch]::StartNew()

    $samples = [System.Collections.Generic.List[object]]::new()
    $prevCpuByPid = @{}
    $exitedCpu = 0.0
    $prevTotalCpu = 0.0
    $prevGpuEng = $null
    try { $prevGpuEng = $gpuEngCat.ReadCategory()['utilization percentage'] } catch { }
    $null = $cpuTotalCounter.NextValue()

    $mainHwnd = [IntPtr]::Zero
    $shownAt2560 = $false
    $cdpReady = $false
    $silenceChecked = $false
    $firstVisibleSec = $null
    $firstCdpSec = $null
    $anyFocusTaken = $false
    $exitedEarly = $false
    $scheduledDone = @{}

    # Build official scenario actions (NO playback, NO /track/ pages!)
    $officialActions = [System.Collections.Generic.List[hashtable]]::new()
    if ($Plan.Name -eq 'page') {
        # Safe non-track public routes only (never /track/... which can auto-play).
        $safeRoutes = @('/album/4LH4d3cOWNNsVw41Gqt2kv', '/artist/0k17h0D3J5VfsdmQ1iZtE9', '/playlist/37i9dQZF1DXcBWIGoYBM5M', '/search', '/')
        $t = $activeStart
        foreach ($rt in $safeRoutes) {
            $officialActions.Add(@{ At = $t; Kind = 'cdp-go'; Path = $rt })
            $t += 10
        }
    } elseif ($Plan.Name -eq 'resize') {
        $sizes = @(@($Width,$Height), @(1920,1080), @(1280,800), @(1600,900), @($Width,$Height), @(1440,900), @($Width,$Height))
        $t = $activeStart
        foreach ($sz in $sizes) {
            $officialActions.Add(@{ At = $t; Kind = 'resize'; W = $sz[0]; H = $sz[1] })
            $t += 4
        }
    } elseif ($Plan.Name -eq 'menu') {
        $t = $activeStart
        for ($i = 0; $i -lt 6; $i++) {
            $officialActions.Add(@{ At = $t; Kind = 'cdp-menu-open' })
            $officialActions.Add(@{ At = $t + 2; Kind = 'cdp-menu-close' })
            $t += 4
        }
    } elseif ($Plan.Name -eq 'minimized') {
        $officialActions.Add(@{ At = $activeStart; Kind = 'minimize' })
    } elseif ($Plan.Name -eq 'tray') {
        $officialActions.Add(@{ At = $activeStart; Kind = 'hide' })
    }

    try {
        for ($sec = 1; $sec -le $totalSec; $sec++) {
            $targetMs = $sec * 1000
            if ($sec -le 8) {
                while ($sw.ElapsedMilliseconds -lt $targetMs) {
                    $infoEarly = Get-OfficialLabPids -OfficialDir $officialDir
                    if ($infoEarly.Pids.Count -gt 0) {
                        [void][BenchWin]::ApplyNoActivateTree([int[]]$infoEarly.Pids)
                        $mutedEarly = [LabMute]::Run($officialDir)
                        foreach ($mLine in $mutedEarly) { $actionLogs.Add("t=${sec}s mute: $mLine") }
                    }
                    $rem = [int]($targetMs - $sw.ElapsedMilliseconds)
                    if ($rem -gt 0) { Start-Sleep -Milliseconds ([math]::Min(150, $rem)) }
                }
            } else {
                $waitMs = [int]($targetMs - $sw.ElapsedMilliseconds)
                if ($waitMs -gt 0) { Start-Sleep -Milliseconds $waitMs }
            }

            $info = Get-OfficialLabPids -OfficialDir $officialDir
            if ($info.Pids.Count -eq 0) {
                if ($sec -gt 14) {
                    $exitedEarly = $true
                    break
                }
                continue
            }

            # Keep any local audio session of the isolated official dir muted; abort if an unmuted active local session ever appears.
            $mutedNow = [LabMute]::Run($officialDir)
            if ($mutedNow.Count -gt 0) {
                foreach ($mLine in $mutedNow) {
                    $actionLogs.Add("t=${sec}s mute: $mLine")
                    if ($mLine -match 'state 1 wasMuted False') {
                        throw "ABORT: isolated official client opened an active unmuted local audio session ($mLine); muted and stopping."
                    }
                }
            }

            $snap = Sample-ProcessTree -RootPid $info.RootPid -ExplicitPids ([int[]]$info.Pids) -PrevCpuByPid $prevCpuByPid -ExitedCpuSec ([ref]$exitedCpu) -PrevGpuEng $prevGpuEng
            $prevGpuEng = $snap.GpuEngSample
            $elapsedSec = [math]::Round($sw.Elapsed.TotalSeconds, 3)

            # Locate the main Spotify window (even while minimized at startup)
            if ($mainHwnd -eq [IntPtr]::Zero -or -not [BenchWin]::IsWindow($mainHwnd)) {
                $cand = [BenchWin]::FindMainWindow([int[]]$info.Pids, $true)
                if ($cand -eq [IntPtr]::Zero) {
                    $cand = [BenchWin]::FindMainWindow([int[]]$info.Pids, $false)
                }
                if ($cand -ne [IntPtr]::Zero) {
                    $mainHwnd = $cand
                    [void][BenchWin]::EnsureNoActivateStyle($mainHwnd)
                }
            }

            # Once CDP responds, verify silence (not playing) and reveal window non-activating at 2560x1440
            if (-not $cdpReady -and $sec -ge 4) {
                try {
                    $targets = Invoke-RestMethod -Uri 'http://127.0.0.1:9333/json/list' -TimeoutSec 2 -ErrorAction Stop
                    if ($targets | Where-Object { $_.type -eq 'page' -and $_.url -like '*xpui.app.spotify.com*' }) {
                        $cdpReady = $true
                        $firstCdpSec = $elapsedSec
                        $actionLogs.Add("t=${elapsedSec}s cdp ready")
                    }
                } catch { }
            }

            if ($cdpReady -and -not $silenceChecked) {
                # Read-only DOM check only: NEVER click play/pause/mute in the UI (could propagate over Connect to the owner's device).
                # Local silence is enforced and verified via WASAPI LabMute.cs (strictly scoped to $officialDir) + local <audio>/<video> elements.
                $chk = Invoke-OfficialCdpEval -Js '(() => { const media = [...document.querySelectorAll("audio,video")].some(m => !m.paused && !m.muted); return JSON.stringify({ media }); })()'
                $actionLogs.Add("t=${elapsedSec}s silence-check exit=$($chk.ExitCode) out=$($chk.Output)")
                if ($chk.ExitCode -eq 0 -and $chk.Output -match '"media":true') {
                    throw "ABORT: isolated official client reported active local media element ($($chk.Output)); stopping immediately."
                }
                $silenceChecked = $true
            }

            if (-not $shownAt2560 -and $cdpReady -and $mainHwnd -ne [IntPtr]::Zero) {
                # Stamp WS_EX_NOACTIVATE first, then show without activating at 2560x1440 behind all windows.
                [void][BenchWin]::ApplyNoActivateTree([int[]]$info.Pids)
                [void][BenchWin]::ShowNoActivate($mainHwnd)
                [void][BenchWin]::ResizeNoActivate($mainHwnd, $Width, $Height)
                $szNow = [BenchWin]::GetWindowSize($mainHwnd)
                $snap.WinW = $szNow[0]
                $snap.WinH = $szNow[1]
                $snap.WinVisible = [BenchWin]::IsWindowVisible($mainHwnd)
                $snap.WinMinimized = [BenchWin]::IsIconic($mainHwnd)
                $snap.NoActivateStyle = [BenchWin]::HasNoActivateStyle($mainHwnd)
                if ($snap.WinVisible -and $null -eq $firstVisibleSec) { $firstVisibleSec = $elapsedSec }
                $shownAt2560 = $true
                $actionLogs.Add("t=${elapsedSec}s shown non-activating $($snap.WinW)x$($snap.WinH) noAct=$($snap.NoActivateStyle)")
            }

            # Execute scheduled official scenario actions (only after launcher finishes & CDP is ready)
            if ($cdpReady) {
                for ($ai = 0; $ai -lt $officialActions.Count; $ai++) {
                    if ($scheduledDone.ContainsKey($ai)) { continue }
                    $act = $officialActions[$ai]
                    if ($sec -ge $act.At) {
                        if ($act.Kind -eq 'resize' -and $mainHwnd -ne [IntPtr]::Zero) {
                            [void][BenchWin]::ResizeNoActivate($mainHwnd, $act.W, $act.H)
                            $actionLogs.Add("t=${elapsedSec}s resize $($act.W)x$($act.H)")
                        } elseif ($act.Kind -eq 'minimize' -and $mainHwnd -ne [IntPtr]::Zero) {
                            [void][BenchWin]::MinimizeNoActivate($mainHwnd)
                            $actionLogs.Add("t=${elapsedSec}s minimize")
                        } elseif ($act.Kind -eq 'hide' -and $mainHwnd -ne [IntPtr]::Zero) {
                            [void][BenchWin]::HideNoActivate($mainHwnd)
                            $actionLogs.Add("t=${elapsedSec}s hide")
                        } elseif ($act.Kind -eq 'cdp-go') {
                            $pEsc = $act.Path
                            $js = "(() => { window.history.pushState({}, '', '$pEsc'); window.dispatchEvent(new PopStateEvent('popstate')); return location.pathname; })()"
                            $rCdp = Invoke-OfficialCdpEval -Js $js
                            $actionLogs.Add("t=${elapsedSec}s cdp-go $pEsc -> $($rCdp.Output)")
                        } elseif ($act.Kind -eq 'cdp-menu-open') {
                            $js = '(() => { const b = document.querySelector("[data-testid=\"user-widget-link\"], [data-testid=\"more-button\"]"); if (b) { b.click(); return "clicked:" + b.getAttribute("data-testid"); } return "none"; })()'
                            $rCdp = Invoke-OfficialCdpEval -Js $js
                            $actionLogs.Add("t=${elapsedSec}s cdp-menu-open -> $($rCdp.Output)")
                        } elseif ($act.Kind -eq 'cdp-menu-close') {
                            $js = '(() => { document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", code: "Escape", bubbles: true })); const m = document.querySelector("[data-testid=\"user-widget-menu\"]"); if (m) { const b = document.querySelector("[data-testid=\"user-widget-link\"]"); if (b) b.click(); } return "closed"; })()'
                            $rCdp = Invoke-OfficialCdpEval -Js $js
                            $actionLogs.Add("t=${elapsedSec}s cdp-menu-close -> $($rCdp.Output)")
                        }
                        $scheduledDone[$ai] = $true
                    }
                }
            }

            if ($snap.TookFocus) { $anyFocusTaken = $true }
            $deltaCpu = [math]::Max(0.0, $snap.CpuTimeSec - $prevTotalCpu)
            $prevTotalCpu = $snap.CpuTimeSec
            $procCpuPct = [math]::Round($deltaCpu * 100.0, 2)
            $stage = if ($sec -lt $activeStart) { 'warmup' } elseif ($sec -le $activeEnd) { $Plan.Name } else { 'cooldown' }

            $samples.Add([pscustomobject]@{
                t_s = $elapsedSec
                sec = $sec
                stage = $stage
                proc_count = $snap.ProcCount
                private_bytes = $snap.PrivateBytes
                working_set_bytes = $snap.WorkingSetBytes
                private_ws_bytes = $snap.PrivateWsBytes
                cpu_time_s = $snap.CpuTimeSec
                cpu_pct = $procCpuPct
                threads = $snap.Threads
                handles = $snap.Handles
                gpu_committed_bytes = $snap.GpuCommittedBytes
                gpu_dedicated_bytes = $snap.GpuDedicatedBytes
                gpu_shared_bytes = $snap.GpuSharedBytes
                win_w = $snap.WinW
                win_h = $snap.WinH
                win_visible = [int]$snap.WinVisible
                win_minimized = [int]$snap.WinMinimized
                no_activate = [int]$snap.NoActivateStyle
                took_focus = [int]$snap.TookFocus
                sys_cpu_pct = $snap.SysCpuPct
                sys_gpu_pct = $snap.SysGpuPct
                build_procs = $snap.BuildProcs
            })
        }
        # End-of-run read-only local silence verification via CDP + WASAPI LabMute before stopping
        if ($cdpReady) {
            $chkEnd = Invoke-OfficialCdpEval -Js '(() => { const media = [...document.querySelectorAll("audio,video")].some(m => !m.paused && !m.muted); return JSON.stringify({ media }); })()'
            $actionLogs.Add("end silence-check exit=$($chkEnd.ExitCode) out=$($chkEnd.Output)")
            if ($chkEnd.ExitCode -eq 0 -and $chkEnd.Output -match '"media":true') {
                throw "ABORT: isolated official client reported active local media element at end of run ($($chkEnd.Output))."
            }
        }
    } finally {
        if ($launcher -and -not $launcher.HasExited) {
            $null = $launcher.WaitForExit(15000)
        }
        $stopOut = & pwsh -NoProfile -File $officialTool stop 2>&1
        $actionLogs.Add("stop: $($stopOut -join ' | ')")
        $actionLogs | Set-Content -Path $logFile -Encoding UTF8
    }

    $samples | Export-Csv -Path $csvFile
    $active = @($samples | Where-Object { $_.stage -eq $Plan.Name })
    if ($active.Count -eq 0) { $active = @($samples) }
    $tailCount = [math]::Max(1, [math]::Min(10, $active.Count))
    $tail = @($active | Select-Object -Last $tailCount)

    $activeCpuSec = if ($active.Count -ge 2) {
        [math]::Round(($active[-1].cpu_time_s - $active[0].cpu_time_s), 3)
    } elseif ($active.Count -eq 1) {
        [math]::Round($active[0].cpu_time_s, 3)
    } else { 0.0 }
    $activeDur = [math]::Max(1.0, ($active.Count - 1))
    $avgCpuPct = [math]::Round(($activeCpuSec / $activeDur) * 100.0, 2)
    $winSamples = @($samples | Where-Object { $_.win_visible -eq 1 -and $_.win_w -gt 0 })
    $observedWin = if ($winSamples.Count -gt 0) { "$($winSamples[0].win_w)x$($winSamples[0].win_h)" } else { '0x0' }

    $runSummary = [ordered]@{
        scenario = $Plan.Name
        run = $RunIndex
        exit_code = 0
        exited_early = $exitedEarly
        took_focus = $anyFocusTaken
        observed_window = $observedWin
        first_visible_s = $firstVisibleSec
        first_frame_t_s = $null
        first_trace_wall_s = $null
        first_usable_s = $firstCdpSec
        stderr_lines = 0
        samples_count = $samples.Count
        private_mib_end = [math]::Round((Get-Median ($tail | ForEach-Object { $_.private_bytes / 1MB })), 2)
        private_mib_peak = [math]::Round((($active | Measure-Object -Property private_bytes -Maximum).Maximum / 1MB), 2)
        ws_mib_end = [math]::Round((Get-Median ($tail | ForEach-Object { $_.working_set_bytes / 1MB })), 2)
        ws_mib_peak = [math]::Round((($active | Measure-Object -Property working_set_bytes -Maximum).Maximum / 1MB), 2)
        private_ws_mib_end = [math]::Round((Get-Median ($tail | ForEach-Object { $_.private_ws_bytes / 1MB })), 2)
        gpu_committed_mib_end = [math]::Round((Get-Median ($tail | ForEach-Object { $_.gpu_committed_bytes / 1MB })), 2)
        gpu_committed_mib_peak = [math]::Round((($active | Measure-Object -Property gpu_committed_bytes -Maximum).Maximum / 1MB), 2)
        gpu_dedicated_mib_end = [math]::Round((Get-Median ($tail | ForEach-Object { $_.gpu_dedicated_bytes / 1MB })), 2)
        gpu_shared_mib_end = [math]::Round((Get-Median ($tail | ForEach-Object { $_.gpu_shared_bytes / 1MB })), 2)
        cpu_time_total_s = if ($samples.Count) { $samples[-1].cpu_time_s } else { 0.0 }
        cpu_time_active_s = $activeCpuSec
        cpu_avg_pct = $avgCpuPct
        threads_end = [int](Get-Median ($tail | ForEach-Object { [double]$_.threads }))
        threads_peak = [int](($active | Measure-Object -Property threads -Maximum).Maximum)
        handles_end = [int](Get-Median ($tail | ForEach-Object { [double]$_.handles }))
        handles_peak = [int](($active | Measure-Object -Property handles -Maximum).Maximum)
        proc_count_max = [int](($active | Measure-Object -Property proc_count -Maximum).Maximum)
        sys_cpu_median_pct = Get-Median ($active | ForEach-Object { [double]$_.sys_cpu_pct })
        sys_gpu_median_pct = Get-Median ($active | ForEach-Object { [double]$_.sys_gpu_pct })
        build_procs_max = [int](($samples | Measure-Object -Property build_procs -Maximum).Maximum)
        frames_total = 0
        frames_active = 0
        ui_p50_ms = $null; ui_p95_ms = $null; ui_p99_ms = $null
        encode_p50_ms = $null; encode_p95_ms = $null; encode_p99_ms = $null
        cpu_frame_p50_ms = $null; cpu_frame_p95_ms = $null; cpu_frame_p99_ms = $null
        gpu_frame_p50_ms = $null; gpu_frame_p95_ms = $null; gpu_frame_p99_ms = $null
        interval_p50_ms = $null; interval_p95_ms = $null; interval_p99_ms = $null
        run_dir = $runDir
    }
    ($runSummary | ConvertTo-Json -Depth 5) | Set-Content -Path (Join-Path $runDir 'run-summary.json') -Encoding UTF8

    $focusTag = if ($anyFocusTaken) { ' FOCUS-STOLEN!' } else { '' }
    Write-Host ("  -> end Procs={0}, Priv={1} MiB, WS={2} MiB, PrivWS={3} MiB, GPU={4} MiB, CPU={5}s ({6}%), Thr={7}, Hnd={8}, Win={9}, HostCPU={10}% BuildProcs={11}{12}" -f `
        $runSummary.proc_count_max, $runSummary.private_mib_end, $runSummary.ws_mib_end, $runSummary.private_ws_mib_end, `
        $runSummary.gpu_committed_mib_end, $runSummary.cpu_time_active_s, $runSummary.cpu_avg_pct, `
        $runSummary.threads_end, $runSummary.handles_end, $runSummary.observed_window, `
        $runSummary.sys_cpu_median_pct, $runSummary.build_procs_max, $focusTag)

    return $runSummary
}

# ---------------------------------------------------------------------------
# Run all requested scenarios and aggregate medians across runs
# ---------------------------------------------------------------------------
$allScenarioResults = [System.Collections.Generic.List[object]]::new()
$anyProvisional = [bool]$Provisional
$anyFocus = $false
$maxBuildProcs = 0

foreach ($scName in $expandedScenarios) {
    $plan = Build-ScenarioPlan -ScenarioName $scName
    $runsData = [System.Collections.Generic.List[object]]::new()
    for ($r = 1; $r -le $Runs; $r++) {
        $res = if ($Target -eq 'official') {
            Invoke-OfficialRun -Plan $plan -RunIndex $r
        } else {
            Invoke-SingleRun -Plan $plan -RunIndex $r
        }
        $runsData.Add($res)
        if ($res.took_focus) { $anyFocus = $true }
        if ($res.build_procs_max -gt $maxBuildProcs) { $maxBuildProcs = $res.build_procs_max }
        if ($res.build_procs_max -gt 0 -or ($null -ne $res.sys_cpu_median_pct -and $res.sys_cpu_median_pct -gt 25.0)) {
            $anyProvisional = $true
        }
        Start-Sleep -Seconds 2
    }

    $medOf = {
        param([string]$Prop)
        $vals = @($runsData | ForEach-Object { $_[$Prop] } | Where-Object { $null -ne $_ } | ForEach-Object { [double]$_ })
        return Get-Median $vals
    }

    $agg = [ordered]@{
        scenario = $scName
        note = $plan.Note
        runs = $Runs
        duration_s = $plan.TotalSec
        observed_window = $runsData[0].observed_window
        any_focus_taken = (@($runsData | Where-Object { $_.took_focus }).Count -gt 0)
        any_early_exit = (@($runsData | Where-Object { $_.exited_early }).Count -gt 0)
        stderr_lines_max = ($runsData | ForEach-Object { $_.stderr_lines } | Measure-Object -Maximum).Maximum
        first_visible_s = (& $medOf 'first_visible_s')
        first_frame_t_s = (& $medOf 'first_frame_t_s')
        first_trace_wall_s = (& $medOf 'first_trace_wall_s')
        first_usable_s = (& $medOf 'first_usable_s')
        private_mib_end = (& $medOf 'private_mib_end')
        private_mib_peak = (& $medOf 'private_mib_peak')
        ws_mib_end = (& $medOf 'ws_mib_end')
        ws_mib_peak = (& $medOf 'ws_mib_peak')
        private_ws_mib_end = (& $medOf 'private_ws_mib_end')
        gpu_committed_mib_end = (& $medOf 'gpu_committed_mib_end')
        gpu_committed_mib_peak = (& $medOf 'gpu_committed_mib_peak')
        gpu_dedicated_mib_end = (& $medOf 'gpu_dedicated_mib_end')
        gpu_shared_mib_end = (& $medOf 'gpu_shared_mib_end')
        cpu_time_active_s = (& $medOf 'cpu_time_active_s')
        cpu_avg_pct = (& $medOf 'cpu_avg_pct')
        threads_end = (& $medOf 'threads_end')
        threads_peak = (& $medOf 'threads_peak')
        handles_end = (& $medOf 'handles_end')
        handles_peak = (& $medOf 'handles_peak')
        proc_count_max = (& $medOf 'proc_count_max')
        frames_total = (& $medOf 'frames_total')
        frames_active = (& $medOf 'frames_active')
        ui_p50_ms = (& $medOf 'ui_p50_ms')
        ui_p95_ms = (& $medOf 'ui_p95_ms')
        ui_p99_ms = (& $medOf 'ui_p99_ms')
        encode_p50_ms = (& $medOf 'encode_p50_ms')
        encode_p95_ms = (& $medOf 'encode_p95_ms')
        encode_p99_ms = (& $medOf 'encode_p99_ms')
        cpu_frame_p50_ms = (& $medOf 'cpu_frame_p50_ms')
        cpu_frame_p95_ms = (& $medOf 'cpu_frame_p95_ms')
        cpu_frame_p99_ms = (& $medOf 'cpu_frame_p99_ms')
        gpu_frame_p50_ms = (& $medOf 'gpu_frame_p50_ms')
        gpu_frame_p95_ms = (& $medOf 'gpu_frame_p95_ms')
        gpu_frame_p99_ms = (& $medOf 'gpu_frame_p99_ms')
        interval_p50_ms = (& $medOf 'interval_p50_ms')
        interval_p95_ms = (& $medOf 'interval_p95_ms')
        interval_p99_ms = (& $medOf 'interval_p99_ms')
        sys_cpu_median_pct = (& $medOf 'sys_cpu_median_pct')
        sys_gpu_median_pct = (& $medOf 'sys_gpu_median_pct')
        build_procs_max = ($runsData | ForEach-Object { $_.build_procs_max } | Measure-Object -Maximum).Maximum
        per_run = $runsData.ToArray()
    }
    $allScenarioResults.Add($agg)
}

$summary = [ordered]@{
    schema = 'gravify-bench-v1'
    date = (Get-Date -Format 'yyyy-MM-dd HH:mm:ss zzz')
    target = $Target
    signed_out = [bool]$SignedOut
    quick_mode = [bool]$Quick
    provisional = $anyProvisional
    provisional_reason = if ($anyProvisional) { "Host load / concurrent builds detected (max build procs=$maxBuildProcs) or -Provisional set; re-run on quiet PC for final frame times." } else { '' }
    any_focus_taken = $anyFocus
    window_target = "${Width}x${Height}"
    runs_per_scenario = $Runs
    frame_source = if ($Target -eq 'official') {
        'none (official client; ETW PresentMon skipped: not elevated; --remote-debugging-port=9333 active via lab-official.ps1)'
    } elseif ($isAdmin) {
        'RUST_GLASS_TRACE (elevated; ETW PresentMon optional)'
    } else {
        'RUST_GLASS_TRACE (ETW PresentMon skipped: not elevated)'
    }
    build = [ordered]@{
        exe_name = $exeItem.Name
        exe_bytes = $exeItem.Length
        exe_sha256_12 = $exeHash
        exe_mtime = $exeItem.LastWriteTime.ToString('yyyy-MM-dd HH:mm:ss')
        note = $BuildNote
    }
    host = [ordered]@{
        os = "$($osInfo.Caption) ($($osInfo.Version), Build $($osInfo.BuildNumber))"
        ram_gib = [math]::Round($osInfo.TotalVisibleMemorySize / 1MB, 1)
        cpu = "$($cpuInfo.Name) ($($cpuInfo.NumberOfCores)C/$($cpuInfo.NumberOfLogicalProcessors)T)"
        gpus = @($gpuInfo | ForEach-Object { "$($_.Name) (driver $($_.DriverVersion))" })
        max_build_procs = $maxBuildProcs
    }
    scenarios = $allScenarioResults.ToArray()
}

$summaryPath = if ($SummaryJson) { $SummaryJson } else { Join-Path $OutDir 'summary.json' }
($summary | ConvertTo-Json -Depth 7) | Set-Content -Path $summaryPath -Encoding UTF8

# Render concise Markdown table
$md = [System.Collections.Generic.List[string]]::new()
$statusLabel = if ($summary.provisional) { 'PROVISIONAL (host busy)' } else { 'QUIET HOST' }
$md.Add("# Benchmark Summary: $Target ($statusLabel)")
$md.Add('')
$md.Add("- Date: $($summary.date)")
$md.Add("- Build: $($summary.build.exe_name) ($($summary.build.exe_bytes) B, sha256:$($summary.build.exe_sha256_12), mtime $($summary.build.exe_mtime)) $($summary.build.note)")
$md.Add("- Window target: $($summary.window_target) | Runs per scenario: $Runs (median) | Frame source: $($summary.frame_source)")
$md.Add("- Host: $($summary.host.os), $($summary.host.cpu), $($summary.host.ram_gib) GiB RAM, $($summary.host.gpus -join '; ')")
$md.Add("- Focus ever taken: $($summary.any_focus_taken) | Max concurrent build processes: $($summary.host.max_build_procs)")
$md.Add('')
$md.Add('| Scenario | Dur (s) | Priv end/peak (MiB) | WS end (MiB) | Priv WS (MiB) | GPU Comm end/peak (MiB) | CPU active s (%) | Thr | Hnd | Frames | UI+Enc p50/p95/p99 (ms) | Host CPU/GPU % |')
$md.Add('| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |')
foreach ($s in $allScenarioResults) {
    $fmt = { param($v) if ($null -eq $v) { '-' } else { "$v" } }
    $fr = "$(& $fmt $s.cpu_frame_p50_ms)/$(& $fmt $s.cpu_frame_p95_ms)/$(& $fmt $s.cpu_frame_p99_ms)"
    $md.Add("| $($s.scenario) | $($s.duration_s) | $($s.private_mib_end) / $($s.private_mib_peak) | $($s.ws_mib_end) | $($s.private_ws_mib_end) | $($s.gpu_committed_mib_end) / $($s.gpu_committed_mib_peak) | $($s.cpu_time_active_s) ($($s.cpu_avg_pct)%) | $($s.threads_end) | $($s.handles_end) | $($s.frames_active) | $fr | $($s.sys_cpu_median_pct)% / $($s.sys_gpu_median_pct)% |")
}

$mdText = $md -join "`n"
$mdPath = if ($ReportMd) { $ReportMd } else { Join-Path $OutDir 'summary.md' }
$mdText | Set-Content -Path $mdPath -Encoding UTF8

Write-Host ''
Write-Host $mdText
Write-Host ''
Write-Host "Raw outputs: $OutDir"
Write-Host "Summary JSON: $summaryPath"
