# Samples the native app's RAM and VRAM so changes can be compared.
#
#   .\scripts\measure-native-memory.ps1 -Label "idle feed" -Seconds 60
#
# Run it with the app open on the page being measured. Each sample is
# appended to the CSV (default: docs/native-memory.csv) and a summary row is
# printed at the end. Reads only performance counters; changes nothing.
param(
    [string]$Label = "sample",
    [int]$Seconds = 60,
    [int]$Interval = 5,
    [string]$Process = "vrcx-0-native",
    [string]$Csv = (Join-Path $PSScriptRoot "..\docs\native-memory.csv")
)

$proc = Get-Process -Name $Process -ErrorAction SilentlyContinue | Select-Object -First 1
if (-not $proc) {
    Write-Error "$Process is not running."
    exit 1
}
$procId = $proc.Id

# Task Manager's "Memory" column (the private working set).
function Get-PrivateWorkingSetMb {
    $c = Get-CimInstance Win32_PerfFormattedData_PerfProc_Process -Filter "IDProcess = $procId" -ErrorAction SilentlyContinue
    if (-not $c) { return 0 }
    [math]::Round($c.WorkingSetPrivate / 1MB, 1)
}

function Get-GpuMb([string]$counter) {
    $set = Get-Counter "\GPU Process Memory(pid_${procId}_*)\$counter" -ErrorAction SilentlyContinue
    if (-not $set) { return 0 }
    [math]::Round(($set.CounterSamples | Measure-Object CookedValue -Sum).Sum / 1MB, 1)
}

$rows = @()
$end = (Get-Date).AddSeconds($Seconds)
do {
    $p = Get-Process -Id $procId -ErrorAction SilentlyContinue
    if (-not $p) { Write-Error "$Process exited."; break }
    $rows += [pscustomobject]@{
        Time        = (Get-Date).ToString("s")
        Label       = $Label
        TaskManagerMB = Get-PrivateWorkingSetMb
        PrivateMB   = [math]::Round($p.PrivateMemorySize64 / 1MB, 1)
        WorkingSetMB = [math]::Round($p.WorkingSet64 / 1MB, 1)
        GpuDedicatedMB = Get-GpuMb "Dedicated Usage"
        GpuSharedMB = Get-GpuMb "Shared Usage"
    }
    Write-Host ($rows[-1] | Format-Table -HideTableHeaders | Out-String).Trim()
    if ((Get-Date) -lt $end) { Start-Sleep -Seconds $Interval }
} while ((Get-Date) -lt $end)

if ($rows.Count -gt 0) {
    $dir = Split-Path $Csv
    if (-not (Test-Path $dir)) { New-Item -ItemType Directory -Force $dir | Out-Null }
    # A file from an older version of this script lacks the newer columns.
    if ((Test-Path $Csv) -and -not ((Get-Content $Csv -TotalCount 1) -match 'TaskManagerMB')) {
        Move-Item $Csv ($Csv -replace '\.csv$', '.old.csv') -Force
    }
    $rows | Export-Csv -Path $Csv -Append -NoTypeInformation
    $avg = { param($k) [math]::Round(($rows | Measure-Object $k -Average).Average, 1) }
    Write-Host ""
    Write-Host ("{0}: Task Manager {6} MB, private {1} MB, working set {2} MB, GPU dedicated {3} MB, GPU shared {4} MB ({5} samples)" -f `
        $Label, (& $avg PrivateMB), (& $avg WorkingSetMB), (& $avg GpuDedicatedMB), (& $avg GpuSharedMB), $rows.Count, (& $avg TaskManagerMB))
}
