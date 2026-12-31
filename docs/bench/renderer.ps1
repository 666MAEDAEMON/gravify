# The whole app with both renderers in turn, silent, signed out and left of every screen.
# Pass a release build of gravify-app with the feature `silent`, and where the launcher of the lab is.
param([Parameter(Mandatory)][string]$Exe, [Parameter(Mandatory)][string]$Csv, [Parameter(Mandatory)][string]$Launcher,
      [int]$Runs = 5, [int]$Seconds = 8, [string]$Script = '', [string[]]$Backends = @('wgpu', 'd3d11'))
$ErrorActionPreference = 'Stop'
$Exe = (Resolve-Path $Exe).Path
Add-Type @'
using System; using System.Runtime.InteropServices;
public static class Seen {
  delegate bool P(IntPtr h, IntPtr l);
  [DllImport("user32.dll")] static extern bool EnumWindows(P p, IntPtr l);
  [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
  [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr h, out R r);
  struct R { public int Left, Top, Right, Bottom; }
  [DllImport("user32.dll")] static extern bool PostMessageW(IntPtr h, uint m, IntPtr w, IntPtr l);
  // The one with a size: the event loop has a visible one without. The app shows its own after its first frame.
  public static IntPtr Window(uint pid) {
    var found = IntPtr.Zero;
    EnumWindows((h, l) => { uint p; R r; GetWindowThreadProcessId(h, out p); if (p == pid && IsWindowVisible(h) && GetWindowRect(h, out r) && r.Right - r.Left > 200) found = h; return true; }, IntPtr.Zero);
    return found;
  }
  public static void Close(IntPtr h) { PostMessageW(h, 0x10, IntPtr.Zero, IntPtr.Zero); }
}
'@
$gpu = [Diagnostics.PerformanceCounterCategory]::new('GPU Process Memory')
$null = $gpu.ReadCategory()
$name = [IO.Path]::GetFileNameWithoutExtension($Exe)
function Get-Ours { Get-Process $name -ErrorAction SilentlyContinue | Where-Object Path -EQ $Exe }
foreach ($run in 1..$Runs) {
    # The one that goes first changes, so that neither profits from it.
    $order = if ($run % 2) { $Backends } else { $Backends[($Backends.Count - 1)..0] }
    foreach ($backend in $order) {
        if (Get-Ours) { throw 'The program of the test runs already' }
        $env:RUST_GLASS_BACKEND = $backend
        $start = @('-NoProfile', '-File', $Launcher, '-Exe', $Exe, '-SignedOut', '-Keep', '-Name', "renderer-$backend", '-At', $Seconds)
        if ($Script) { $start += @('-Script', $Script) }
        $lab = Start-Process pwsh $start -PassThru -WindowStyle Hidden
        while (-not ($proc = Get-Ours)) { if ($lab.HasExited) { throw 'The launcher ended' }; Start-Sleep -Milliseconds 5 }
        while ([Seen]::Window($proc.Id) -eq 0) { if ($proc.HasExited) { throw 'The program ended' }; Start-Sleep -Milliseconds 2 }
        $shown = ([DateTime]::Now - $proc.StartTime).TotalMilliseconds
        $lab.WaitForExit()
        $proc.Refresh()
        $commit = 0L
        $instances = $gpu.ReadCategory()['total committed']
        foreach ($key in $instances.Keys) { if ($key -like "pid_$($proc.Id)_*") { $commit += $instances[$key].RawValue } }
        $loaded = $proc.Modules.ModuleName
        $row = [pscustomobject]@{
            Run = $run; Backend = $backend; ShownMs = [math]::Round($shown)
            PrivateMiB = [math]::Round($proc.PrivateMemorySize64 / 1MB, 1); WorkingMiB = [math]::Round($proc.WorkingSet64 / 1MB, 1)
            GpuMiB = [math]::Round($commit / 1MB, 1); Threads = $proc.Threads.Count
            CpuSeconds = [math]::Round($proc.TotalProcessorTime.TotalSeconds, 2)
            D3D12 = $loaded -contains 'D3D12Core.dll'
        }
        $row | Export-Csv -Append -Path $Csv
        $row | Format-Table -AutoSize | Out-String -Width 160 | Write-Host -NoNewline
        [Seen]::Close([Seen]::Window($proc.Id))
        if (-not $proc.WaitForExit(8000)) { $proc.Kill(); throw 'It did not close by itself' }
    }
}
