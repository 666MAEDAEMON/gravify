# Pass the release rust-glass unit-test executable, once per variant.
# Backend entries accept an optional power preference, e.g. dx12-low.
# A third component is for the separate adapter-scope.patch experiment only.
param([Parameter(Mandatory)][string]$Exe, [Parameter(Mandatory)][string]$Csv,
      [int]$Runs = 5, [string[]]$Hints = @('manual','wide','large','usage','triple'),
      [string]$FontDir = '', [switch]$Large, [switch]$Resume,
      [switch]$Heaps, [int[]]$SettleSeconds = @(), [ValidateRange(1,20)][int]$Cycles = 1, [string[]]$Backends = @('dx12','vulkan'))
$ErrorActionPreference = 'Stop'
$gpu = [Diagnostics.PerformanceCounterCategory]::new('GPU Process Memory')
$null = $gpu.ReadCategory()
$processes = [Diagnostics.PerformanceCounterCategory]::new('Process')
$engines = [Diagnostics.PerformanceCounterCategory]::new('GPU Engine')
$cpu = [Diagnostics.PerformanceCounter]::new('Processor', '% Processor Time', '_Total')
function Get-BusiestEngine($Before, $After, $Device) {
    $totals = @{}
    foreach ($key in $After.Keys) {
        if ($key -like "pid_*_${Device}_eng_*" -and $Before.Contains($key)) {
            $engine = $key -replace '^pid_\d+_', ''
            $totals[$engine] += [Diagnostics.CounterSample]::Calculate($Before[$key].Sample, $After[$key].Sample)
        }
    }
    [math]::Round(($totals.Values | Measure-Object -Maximum).Maximum, 1)
}
foreach ($run in 1..$Runs) {
    foreach ($hint in $Hints) {
        foreach ($backend in $Backends) {
            $api, $power, $filter = $backend.Split('-')
            if (!$power) { $power = 'high' }
            $launch = [Diagnostics.ProcessStartInfo]::new((Resolve-Path $Exe).Path,
                '--ignored --nocapture --test-threads=1 window_memory')
            $launch.UseShellExecute = $false
            $launch.CreateNoWindow = $true
            $launch.RedirectStandardInput = $true
            $launch.RedirectStandardOutput = $true
            $launch.Environment['GLASS_SAMPLE'] = '1'
            $launch.Environment['WGPU_POWER_PREF'] = $power
            $launch.Environment['WGPU_BACKEND'] = $api
            $launch.Environment['RUST_GLASS_BACKEND'] = if ($api -eq 'd3d11') {'d3d11'} else {'wgpu'}
            $launch.Environment['GLASS_DX12_ONLY'] = [string]$filter
            $launch.Environment['GLASS_CYCLES'] = [string]$Cycles
            if ($Heaps) { $launch.Environment['GLASS_HEAPS'] = '1' }
            else { $null = $launch.Environment.Remove('GLASS_HEAPS') }
            if ($Resume) { $launch.Environment['GLASS_RESUME'] = '1' }
            else { $null = $launch.Environment.Remove('GLASS_RESUME') }
            $launch.Environment['GLASS_HINT'] = $hint
            $launch.Environment['GLASS_LATENCY'] = if ($hint -eq 'triple') {'2'} else {'1'}
            $launch.Environment['GLASS_FONTS'] = $FontDir
            if ($Large) { $launch.Environment['GLASS_1440'] = '1' }
            else { $null = $launch.Environment.Remove('GLASS_1440') }
            $proc = [Diagnostics.Process]::Start($launch)
            $samples = @()
            $adapter = ''
            $device = ''
            $load = $null
            $busy = $null
            $heap = @()
            $timing = @()
            $screen = ''
            $wall = $render = $restore = @()
            $cycleMs = $null
            try {
                while ($null -ne ($line = $proc.StandardOutput.ReadLine())) {
                    if ($line -cmatch '^HEAP \w+ (.+)') { $heap = $Matches[1].Split(' ') }
                    if ($line -cmatch '^COMPACT') { Write-Host $line }
                    if ($line -cmatch '^OUTPUT (.+)') { $screen = $Matches[1] }
                    if ($line -cmatch '^WALL (.+)') { $wall = $Matches[1].Split(' ') }
                    if ($line -cmatch '^GPU_TIME (.+)') { $render = $Matches[1].Split(' ') }
                    if ($line -cmatch '^RESUME(\d*) (.+)') {
                        $times = $Matches[2].Split(' ')
                        if (!$Matches[1]) { $restore = $times }
                        $cycleMs = $times[2]
                    }
                    if ($line -cmatch '^DEVICE (.+)') { $adapter = $Matches[1] }
                    if ($line -match 'TIMING (.+)') { $timing = $Matches[1].Split(' ') }
                    if ($line -match 'SAMPLE (\w+) (\d+) (\d+)') {
                        $stage = $Matches[1]
                        $used = $Matches[2]
                        $reserved = $Matches[3]
                        if ($stage -eq 'scroll') {
                            $load = [math]::Round($cpu.NextValue(), 1)
                            $busy = Get-BusiestEngine $before ($engines.ReadCategory()['utilization percentage']) $device
                        }
                        $captures = @(0)
                        if ($stage -eq 'compact') { $captures += $SettleSeconds }
                        $timer = [Diagnostics.Stopwatch]::StartNew()
                        foreach ($second in $captures) {
                            if ($second -gt 0) {
                                Start-Sleep -Milliseconds ([math]::Max(0, [int]($second * 1000 - $timer.ElapsedMilliseconds)))
                                $stage = "wait$second"
                                $heap = @()
                            }
                            $proc.Refresh()
                            $commit = 0L
                            $instances = $gpu.ReadCategory()['total committed']
                            foreach ($key in $instances.Keys) {
                                if ($key -like "pid_$($proc.Id)_*") {
                                    $commit += $instances[$key].RawValue
                                    if ($instances[$key].RawValue -gt 1MB) { $device = $key -replace '^pid_\d+_', '' }
                                }
                            }
                            $category = $processes.ReadCategory()
                            $privateWorking = $null
                            foreach ($name in $category['id process'].Keys) {
                                if ($category['id process'][$name].RawValue -eq $proc.Id) {
                                    $privateWorking = $category['working set - private'][$name].RawValue
                                    break
                                }
                            }
                            $libs = if ($Heaps) { $proc.Modules.ModuleName }
                            $samples += [pscustomobject]@{
                                D3D12Core=$libs -contains 'D3D12Core.dll'
                                Nvidia=$libs -contains 'nvwgf2umx.dll'
                                Compiler=$libs -contains 'd3dcompiler_47.dll'
                                Run=$run; Backend=$backend; Hint=$hint; Stage=$stage
                                CycleMs=if ($stage -like 'shown*') { $cycleMs }
                                HeapBusy=$heap[0]; HeapCommitted=$heap[1]; VirtualPrivate=$heap[2]
                                Private=$proc.PrivateMemorySize64; Working=$proc.WorkingSet64
                                Committed=$commit; Threads=$proc.Threads.Count
                                Used=$used; Reserved=$reserved; PrivateWorking=$privateWorking
                            }
                        }
                        if ($stage -eq 'tiny') {
                            $before = $engines.ReadCategory()['utilization percentage']
                            $null = $cpu.NextValue()
                        }
                        $proc.StandardInput.WriteLine('go')
                    }
                }
                $proc.WaitForExit()
                if ($proc.ExitCode -or !$adapter -or $timing.Count -ne 3) { throw "Failed $backend $hint" }
                if ($Resume -and $restore.Count -ne 3) { throw 'No restored frame' }
                Write-Host "$run $backend $hint $adapter $timing $wall $restore"
                $samples | Select-Object *, @{n='Adapter';e={$adapter}},
                    @{n='CpuPercent';e={$load}}, @{n='GpuPercent';e={$busy}},
                    @{n='Output';e={$screen}},
                    @{n='Wall50';e={$wall[0]}}, @{n='Wall95';e={$wall[1]}}, @{n='Wall99';e={$wall[2]}},
                    @{n='Render50';e={$render[0]}}, @{n='Render99';e={$render[1]}}, @{n='RenderN';e={$render[2]}},
                    @{n='DeviceMs';e={$restore[0]}}, @{n='ReadyMs';e={$restore[1]}}, @{n='ShowMs';e={$restore[2]}},
                    @{n='P50';e={$timing[0]}}, @{n='P95';e={$timing[1]}}, @{n='P99';e={$timing[2]}} |
                    Export-Csv -Append -Path $Csv
            } finally {
                $proc.StandardInput.Close()
                $proc.Dispose()
            }
        }
    }
}
