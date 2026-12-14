[CmdletBinding()]
param(
    [switch]$NoApp,
    [string]$Account,
    [string]$Workspace,
    [string[]]$ExtraArgs = @()
)

$ErrorActionPreference = "Stop"

$RepoRoot = Split-Path -Parent $PSScriptRoot
$TargetExe = Join-Path $RepoRoot "target\release\gemini-harness.exe"
$LocalAppData = if ($env:LOCALAPPDATA) { $env:LOCALAPPDATA } else { Join-Path $env:USERPROFILE "AppData\Local" }
$LiveDir = Join-Path $LocalAppData "gemini-harness\bin"
$LiveExe = Join-Path $LiveDir "gemini-harness.exe"

function Stop-RunningHarness {
    param([string]$FilterPath)

    $procs = Get-Process -Name "gemini-harness" -ErrorAction SilentlyContinue
    if (-not $procs) {
        return
    }

    foreach ($p in $procs) {
        $procPath = $null
        try { $procPath = $p.Path } catch {}
        if ($FilterPath -and $procPath -and ($procPath -ne $FilterPath)) {
            continue
        }
        Write-Host "Stopping running gemini-harness PID $($p.Id)..."
        Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue
        try {
            $null = $p.WaitForExit(5000)
        } catch {}
    }
}

# If an old process is running directly from target\release, stop it before linking
Stop-RunningHarness -FilterPath $TargetExe

Write-Host "Building release binary..."
Push-Location $RepoRoot
try {
    cargo build --release
    if ($LASTEXITCODE -ne 0) {
        throw "cargo build --release failed with exit code $LASTEXITCODE"
    }
} finally {
    Pop-Location
}

if (-not (Test-Path $TargetExe)) {
    throw "Expected release binary not found at $TargetExe"
}

# Stop any remaining live gemini-harness instance before swapping
Stop-RunningHarness

New-Item -ItemType Directory -Force -Path $LiveDir | Out-Null
Copy-Item -Path $TargetExe -Destination $LiveExe -Force
Write-Host "Swapped release binary -> $LiveExe"

$LaunchArgs = @()
if (-not $NoApp) {
    $LaunchArgs += "--app"
}
if ($Account) {
    $LaunchArgs += @("--account", $Account)
}
if ($Workspace) {
    $LaunchArgs += @("--workspace", $Workspace)
}
if ($ExtraArgs.Count -gt 0) {
    $LaunchArgs += $ExtraArgs
}

Write-Host "Launching $LiveExe $($LaunchArgs -join ' ')"
Start-Process -FilePath $LiveExe -ArgumentList $LaunchArgs
