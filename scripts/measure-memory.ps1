<#
.SYNOPSIS
  Measures the memory of the app and its whole process tree, WebView2's children included.

.DESCRIPTION
  Start the app first and leave it in the state to compare: Settings closed, Glass off, the notch at rest, the taskbar on.
  The script waits for the settle time, then samples while you leave the PC alone, and writes a Markdown report with:
    - commit: private bytes, summed over the tree
    - RAM: private working set, summed over the same tree
    - GPU memory committed by the tree, where Windows has the counter
    - the GPU process and each renderer on its own line
    - the display resolution, scaling and number of active displays, the build, and the app's visible windows
  Figures are the median of the samples. Nothing is changed and nothing is sent anywhere.

.PARAMETER Label
  What is being measured, e.g. "crest-6add5e0f" or "poc-small-bar". Names the report.

.PARAMETER ProcessName
  The app's process name without .exe. Default: ridge.

.PARAMETER SettleSeconds
  How long to wait before sampling. Default 300 (5 minutes), as the benchmark conditions say.

.PARAMETER SampleSeconds
  How long to sample. Default 64.

.PARAMETER OutDir
  Where the report goes. Default: the current folder.

.EXAMPLE
  .\scripts\measure-memory.ps1 -Label crest-6add5e0f
.EXAMPLE
  .\scripts\measure-memory.ps1 -Label quick-check -SettleSeconds 0 -SampleSeconds 10
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)][ValidatePattern('^[\w.-]+$')][string]$Label,
    [string]$ProcessName = 'ridge',
    [ValidateRange(0, 86400)][int]$SettleSeconds = 300,
    [ValidateRange(2, 86400)][int]$SampleSeconds = 64,
    [string]$OutDir = '.'
)

$ErrorActionPreference = 'Stop'
$inv = [Globalization.CultureInfo]::InvariantCulture

Add-Type -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
using System.Text;

public static class MeasureNative {
    [StructLayout(LayoutKind.Sequential)]
    struct RECT { public int Left, Top, Right, Bottom; }
    delegate bool MonitorProc(IntPtr monitor, IntPtr dc, ref RECT rect, IntPtr data);
    delegate bool WindowProc(IntPtr hwnd, IntPtr data);

    [DllImport("user32.dll")] static extern IntPtr SetThreadDpiAwarenessContext(IntPtr context);
    [DllImport("user32.dll")] static extern bool EnumDisplayMonitors(IntPtr dc, IntPtr clip, MonitorProc proc, IntPtr data);
    [DllImport("shcore.dll")] static extern int GetDpiForMonitor(IntPtr monitor, int type, out uint x, out uint y);
    [DllImport("user32.dll")] static extern bool EnumWindows(WindowProc proc, IntPtr data);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr hwnd);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr hwnd, out uint pid);
    [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr hwnd, out RECT rect);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetWindowText(IntPtr hwnd, StringBuilder text, int max);

    // Physical pixels, whatever this PowerShell's own DPI awareness is.
    static readonly IntPtr PerMonitorV2 = new IntPtr(-4);

    public static string[] Displays() {
        IntPtr before = SetThreadDpiAwarenessContext(PerMonitorV2);
        var found = new List<string>();
        try {
            EnumDisplayMonitors(IntPtr.Zero, IntPtr.Zero, delegate(IntPtr m, IntPtr dc, ref RECT r, IntPtr d) {
                uint x, y;
                int hr = GetDpiForMonitor(m, 0, out x, out y);
                string scale = hr == 0 ? ((int)Math.Round(x * 100.0 / 96.0)) + "%" : "unknown scaling";
                found.Add((r.Right - r.Left) + "x" + (r.Bottom - r.Top) + " at " + scale + (r.Left == 0 && r.Top == 0 ? " (primary)" : ""));
                return true;
            }, IntPtr.Zero);
        } finally { SetThreadDpiAwarenessContext(before); }
        return found.ToArray();
    }

    public static string[] VisibleWindows(int[] pids) {
        IntPtr before = SetThreadDpiAwarenessContext(PerMonitorV2);
        var own = new HashSet<int>(pids);
        var found = new List<string>();
        try {
            EnumWindows(delegate(IntPtr hwnd, IntPtr d) {
                uint pid;
                GetWindowThreadProcessId(hwnd, out pid);
                if (!own.Contains((int)pid) || !IsWindowVisible(hwnd)) return true;
                RECT r;
                if (!GetWindowRect(hwnd, out r) || r.Right - r.Left < 2 || r.Bottom - r.Top < 2) return true;
                var title = new StringBuilder(128);
                GetWindowText(hwnd, title, title.Capacity);
                found.Add((r.Right - r.Left) + "x" + (r.Bottom - r.Top) + " at " + r.Left + "," + r.Top + "  " + title);
                return true;
            }, IntPtr.Zero);
        } finally { SetThreadDpiAwarenessContext(before); }
        return found.ToArray();
    }
}
'@

# The app's processes and everything they started. A child older than its parent is another program that got a reused id.
function Get-Tree {
    $all = @(Get-CimInstance Win32_Process -Property ProcessId, ParentProcessId, Name, CommandLine, CreationDate, ExecutablePath)
    $roots = @($all | Where-Object { $_.Name -eq "$ProcessName.exe" })
    if ($roots.Count -eq 0) { throw "No process named $ProcessName.exe is running. Start the app first." }
    $children = @{}
    foreach ($p in $all) {
        $key = [int]$p.ParentProcessId
        if (-not $children.ContainsKey($key)) { $children[$key] = New-Object System.Collections.ArrayList }
        [void]$children[$key].Add($p)
    }
    $seen = @{}
    $queue = New-Object System.Collections.Queue
    foreach ($r in $roots) { $queue.Enqueue($r) }
    while ($queue.Count -gt 0) {
        $p = $queue.Dequeue()
        $id = [int]$p.ProcessId
        if ($seen.ContainsKey($id)) { continue }
        $seen[$id] = $p
        if ($children.ContainsKey($id)) {
            foreach ($c in $children[$id]) {
                if ($null -eq $c.CreationDate -or $null -eq $p.CreationDate -or $c.CreationDate -ge $p.CreationDate) { $queue.Enqueue($c) }
            }
        }
    }
    @($seen.Values)
}

function Get-Kind($p) {
    if ($p.Name -eq "$ProcessName.exe") { return 'app' }
    if ($p.Name -ne 'msedgewebview2.exe') { return "other ($($p.Name))" }
    if ($p.CommandLine -match '--type=([\w-]+)') {
        switch ($Matches[1]) {
            'gpu-process' { return 'GPU process' }
            'renderer' { return 'renderer' }
            'utility' {
                if ($p.CommandLine -match '--utility-sub-type=([\w.]+)') { return "utility ($($Matches[1]))" }
                return 'utility'
            }
            default { return $Matches[1] }
        }
    }
    'browser'
}

function Get-Median([double[]]$values) {
    if ($values.Count -eq 0) { return $null }
    $s = @($values | Sort-Object)
    $mid = [int][math]::Floor($s.Count / 2)
    if ($s.Count % 2) { return $s[$mid] }
    ($s[$mid - 1] + $s[$mid]) / 2
}

function Format-MB($bytes) {
    if ($null -eq $bytes) { return '-' }
    [math]::Round($bytes / 1MB, 1).ToString('0.0', $inv)
}

# One reading of the whole tree: per process id, its kind, commit, private working set and GPU commit.
function Get-Sample {
    $tree = Get-Tree
    $perf = @{}
    foreach ($row in Get-CimInstance Win32_PerfRawData_PerfProc_Process -Property IDProcess, PrivateBytes, WorkingSetPrivate) {
        $perf[[int]$row.IDProcess] = $row
    }
    $gpu = $null
    try {
        $gpu = @{}
        foreach ($row in Get-CimInstance Win32_PerfFormattedData_GPUPerformanceCounters_GPUProcessMemory -Property Name, TotalCommitted) {
            if ($row.Name -match '^pid_(\d+)_') { $gpu[[int]$Matches[1]] = [double]$gpu[[int]$Matches[1]] + [double]$row.TotalCommitted }
        }
    } catch { $gpu = $null }
    $sample = @{}
    foreach ($p in $tree) {
        $id = [int]$p.ProcessId
        if (-not $perf.ContainsKey($id)) { continue }  # it ended between the two queries
        $sample[$id] = [pscustomobject]@{
            Kind   = Get-Kind $p
            Commit = [double]$perf[$id].PrivateBytes
            Ram    = [double]$perf[$id].WorkingSetPrivate
            Gpu    = if ($null -eq $gpu) { $null } else { [double]$gpu[$id] }
            Path   = $p.ExecutablePath
        }
    }
    $sample
}

# Fails now rather than after five minutes if the app is not running.
$null = Get-Tree

if ($SettleSeconds -gt 0) {
    Write-Host "Settling for $SettleSeconds s. Leave the app and the PC alone."
    Start-Sleep -Seconds $SettleSeconds
}

Write-Host "Sampling for $SampleSeconds s..."
$samples = New-Object System.Collections.ArrayList
$clock = [Diagnostics.Stopwatch]::StartNew()
do {
    [void]$samples.Add((Get-Sample))
    Start-Sleep -Seconds 2
} while ($clock.Elapsed.TotalSeconds -lt $SampleSeconds)

$last = $samples[$samples.Count - 1]
$ids = @($last.Keys)
$changed = @($samples | Where-Object { (@($_.Keys | Sort-Object) -join ',') -ne (@($ids | Sort-Object) -join ',') }).Count
$hasGpu = $null -ne ($last.Values | Select-Object -First 1).Gpu

$totalCommit = Get-Median @($samples | ForEach-Object { ($_.Values | Measure-Object Commit -Sum).Sum })
$totalRam = Get-Median @($samples | ForEach-Object { ($_.Values | Measure-Object Ram -Sum).Sum })
$totalGpu = if ($hasGpu) { Get-Median @($samples | ForEach-Object { ($_.Values | Measure-Object Gpu -Sum).Sum }) } else { $null }

$rows = foreach ($id in $ids) {
    $seen = @($samples | Where-Object { $_.ContainsKey($id) } | ForEach-Object { $_[$id] })
    [pscustomobject]@{
        Kind   = $last[$id].Kind
        Id     = $id
        Commit = Get-Median @($seen | ForEach-Object { $_.Commit })
        Ram    = Get-Median @($seen | ForEach-Object { $_.Ram })
        Gpu    = if ($hasGpu) { Get-Median @($seen | ForEach-Object { $_.Gpu }) } else { $null }
    }
}
$rows = @($rows | Sort-Object Kind, @{ Expression = 'Commit'; Descending = $true })

$exe = ($last.Values | Where-Object { $_.Kind -eq 'app' -and $_.Path } | Select-Object -First 1).Path
$build = 'unknown (the exe path could not be read)'
if ($exe) {
    $info = (Get-Item -LiteralPath $exe).VersionInfo
    $hash = 'unreadable'
    try { $hash = (Get-FileHash -LiteralPath $exe -Algorithm SHA256).Hash.Substring(0, 12).ToLowerInvariant() } catch { }
    $build = "$exe, version $($info.ProductVersion), sha256 $hash"
}
$displays = @([MeasureNative]::Displays())
$windows = @([MeasureNative]::VisibleWindows([int[]]$ids))
$os = Get-CimInstance Win32_OperatingSystem -Property Caption, BuildNumber

$lines = New-Object System.Collections.ArrayList
function Add-Line([string]$text) { [void]$lines.Add($text) }
Add-Line "# Memory: $Label"
Add-Line ''
Add-Line "- Date: $((Get-Date).ToString('yyyy-MM-dd HH:mm', $inv))"
Add-Line "- Build: $build"
Add-Line "- Windows: $($os.Caption), build $($os.BuildNumber)"
Add-Line "- Active displays: $($displays.Count)"
foreach ($d in $displays) { Add-Line "  - $d" }
Add-Line "- Settled for $SettleSeconds s, then $($samples.Count) samples over $([int]$clock.Elapsed.TotalSeconds) s"
$others = @($rows | Where-Object { $_.Kind -like 'other (*' } | ForEach-Object { $_.Kind } | Select-Object -Unique)
if ($others.Count -gt 0) { Add-Line "- **Warning:** the total includes processes that are not the app or WebView2: $($others -join ', '). An app started from the bar is a child of the app. Restart the app and measure again without starting anything from it." }
$paths = @($last.Values | Where-Object { $_.Kind -eq 'app' -and $_.Path } | ForEach-Object { $_.Path } | Select-Object -Unique)
if ($paths.Count -gt 1) { Add-Line "- **Warning:** more than one build named $ProcessName.exe is running, and both are in the total: $($paths -join ', '). Quit one and measure again." }
if ($changed -gt 0) { Add-Line "- **Warning:** the set of processes changed during sampling ($changed of $($samples.Count) samples differ from the last one). Measure again." }
Add-Line ''
Add-Line '| | Commit (MB) | Private working set (MB) | GPU commit (MB) |'
Add-Line '|---|---:|---:|---:|'
Add-Line "| **Total, $($ids.Count) processes** | **$(Format-MB $totalCommit)** | **$(Format-MB $totalRam)** | **$(Format-MB $totalGpu)** |"
foreach ($r in $rows) { Add-Line "| $($r.Kind) ($($r.Id)) | $(Format-MB $r.Commit) | $(Format-MB $r.Ram) | $(Format-MB $r.Gpu) |" }
Add-Line ''
Add-Line 'Visible windows at the end, physical px:'
Add-Line ''
if ($windows.Count -eq 0) { Add-Line '- none' }
foreach ($w in $windows) { Add-Line "- $w" }

if (-not (Test-Path -LiteralPath $OutDir)) { $null = New-Item -ItemType Directory -Path $OutDir }
$file = Join-Path (Resolve-Path -LiteralPath $OutDir).Path ("memory-$Label-" + (Get-Date).ToString('yyyyMMdd-HHmmss', $inv) + '.md')
[IO.File]::WriteAllLines($file, [string[]]$lines.ToArray())
$lines | ForEach-Object { Write-Host $_ }
Write-Host ''
Write-Host "Report: $file"
