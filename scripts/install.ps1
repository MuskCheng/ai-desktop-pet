<#
  One-shot installer for ai-desktop-pet (Windows 10/11 x64).

  Usage:
    powershell -ExecutionPolicy Bypass -File scripts\install.ps1
    powershell -ExecutionPolicy Bypass -File scripts\install.ps1 -Auto
    powershell -ExecutionPolicy Bypass -File scripts\install.ps1 -Auto -DeviceIp 192.168.1.100

  Without -Auto: check the toolchain, fetch the SDK, build, test, verify.
  With -Auto:    everything above, then finish the job like a real installer:
                 install the exe under %LOCALAPPDATA%, register autostart,
                 start the watchdog, wait for the dashboard and open it.
                 Missing prerequisites are installed with winget first.
                 No prompts, no follow-up commands.

  Exit codes: 0 ok | 1 prerequisites | 2 sdk | 3 build | 4 test | 5 verify | 6 device | 7 install
#>
[CmdletBinding()]
param(
    [string]$DeviceIp = '',
    [switch]$SkipTests,
    [switch]$Auto,
    [switch]$NoBrowser
)

$ErrorActionPreference = 'Continue'
# The exe prints UTF-8; without this, redirections and older consoles turn its
# Chinese output into mojibake, which hides the verification lines.
try { [Console]::OutputEncoding = [System.Text.Encoding]::UTF8 } catch { }
try { $OutputEncoding = [System.Text.Encoding]::UTF8 } catch { }
# Windows PowerShell 5.1 decodes child-process output using the console code
# page, so switch it to UTF-8 as well; otherwise Write-Host and the exe's own
# lines disagree and half the log is unreadable.
try { & chcp.com 65001 > $null } catch { }
# Invoke-WebRequest's progress bar shares the line with our own output and
# makes the log look glued together (".../DONE").
$ProgressPreference = 'SilentlyContinue'
$script:repo = Split-Path -Parent $PSScriptRoot
$script:sdk = Join-Path (Split-Path -Parent $script:repo) 'zectrix-local-push-sdk'
$script:sdkUrl = 'https://github.com/itopinion/zectrix-local-push-sdk.git'
$script:port = 18765
$script:dashboard = "http://127.0.0.1:$($script:port)/"

function Step($text) { Write-Host ''; Write-Host "== $text ==" -ForegroundColor Cyan }
function Info($text) { Write-Host "   $text" }
function Fail($code, $text) {
    Write-Host ''
    Write-Host "FAILED: $text" -ForegroundColor Red
    exit $code
}
function Have($name) { return [bool](Get-Command $name -ErrorAction SilentlyContinue) }

# A fresh rustup / CMake / winget install lands on PATH only in *new* shells.
# Pull the machine + user PATH back in so the current session can see it.
function Update-Path {
    $machine = [Environment]::GetEnvironmentVariable('Path', 'Machine')
    $user = [Environment]::GetEnvironmentVariable('Path', 'User')
    $parts = @()
    if ($machine) { $parts += $machine }
    if ($user) { $parts += $user }
    $parts += @(
        (Join-Path $env:USERPROFILE '.cargo\bin'),
        (Join-Path $env:ProgramFiles 'CMake\bin'),
        (Join-Path $env:ProgramFiles 'Git\cmd')
    )
    $env:Path = ($parts | Where-Object { $_ }) -join ';'
}

function Install-WithWinget($id, $override) {
    if (-not (Have 'winget')) {
        Info "winget is unavailable; install '$id' manually"
        return $false
    }
    Info "winget install $id"
    # Avoid $args: PowerShell reserves that name.
    $wargs = @('install', '--id', $id, '-e', '--silent',
               '--accept-package-agreements', '--accept-source-agreements')
    if ($override) { $wargs += @('--override', $override) }
    & winget @wargs
    # winget exits non-zero for "already installed" too, so re-probe PATH instead
    # of trusting $LASTEXITCODE.
    Update-Path
    return $true
}

function Get-Missing {
    $missing = @()
    if (-not (Have 'cargo')) { $missing += 'rustup (cargo/rustc)' }
    if (-not (Have 'cmake')) { $missing += 'cmake' }
    if (-not (Have 'git')) { $missing += 'git' }

    # MSVC: the SDK compiles native Opus through CMake, so the C++ toolchain must exist.
    $hasMsvc = $false
    $vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\vswhere.exe'
    if (Test-Path $vswhere) {
        $vcPath = & $vswhere -latest -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath 2>$null
        if ($LASTEXITCODE -eq 0 -and $vcPath) { $hasMsvc = $true; Info "msvc       : $vcPath" }
    }
    if (-not $hasMsvc) { $missing += 'Visual Studio C++ Build Tools (MSVC)' }
    return $missing
}

Step '[1/6] toolchain'
Info "repository : $script:repo"
Info "sdk path   : $script:sdk"

$cargoBin = Join-Path $env:USERPROFILE '.cargo\bin'
if ((Test-Path (Join-Path $cargoBin 'cargo.exe')) -and -not (Have 'cargo')) {
    $env:Path = "$cargoBin;$env:Path"
}
$cmakeBin = Join-Path $env:ProgramFiles 'CMake\bin'
if ((Test-Path (Join-Path $cmakeBin 'cmake.exe')) -and -not (Have 'cmake')) {
    $env:Path = "$cmakeBin;$env:Path"
}

$missing = Get-Missing
if ($missing.Count -gt 0 -and $Auto) {
    Write-Host ''
    Info 'missing prerequisites, installing with winget (this can take several minutes):'
    foreach ($item in $missing) { Info "  - $item" }
    if (-not (Have 'winget')) {
        Write-Host ''
        Write-Host 'winget is not available on this machine (Windows 10 LTSC or App Installer missing).' -ForegroundColor Yellow
        Write-Host 'Install App Installer from the Microsoft Store, or install the tools manually:' -ForegroundColor Yellow
        Write-Host '  https://rustup.rs  |  https://cmake.org/download/  |  https://git-scm.com/download/win'
        Fail 1 'toolchain incomplete and winget unavailable'
    }
    if ($missing -contains 'rustup (cargo/rustc)') { Install-WithWinget 'Rustlang.Rustup' $null | Out-Null }
    if ($missing -contains 'cmake') { Install-WithWinget 'Kitware.CMake' $null | Out-Null }
    if ($missing -contains 'git') { Install-WithWinget 'Git.Git' $null | Out-Null }
    if ($missing -contains 'Visual Studio C++ Build Tools (MSVC)') {
        Install-WithWinget 'Microsoft.VisualStudio.2022.BuildTools' `
            '--wait --passive --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended' | Out-Null
    }
    Update-Path
    $missing = Get-Missing
}

if ($missing.Count -gt 0) {
    Write-Host ''
    Write-Host 'Missing prerequisites:' -ForegroundColor Yellow
    foreach ($item in $missing) { Write-Host "  - $item" }
    Write-Host ''
    Write-Host 'Install them (elevated PowerShell), then reopen the shell and rerun this script:'
    Write-Host '  winget install --id Rustlang.Rustup -e'
    Write-Host '  winget install --id Kitware.CMake -e'
    Write-Host '  winget install --id Git.Git -e'
    Write-Host '  winget install --id Microsoft.VisualStudio.2022.BuildTools -e --override "--wait --passive --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended"'
    Write-Host ''
    Write-Host 'Or rerun with -Auto to let this script do it.'
    Fail 1 'toolchain incomplete'
}

$rustInfo = (& rustc -vV) -join "`n"
if ($rustInfo -notmatch 'host: x86_64-pc-windows-msvc') {
    Info 'WARNING: rustc host is not x86_64-pc-windows-msvc.'
    Info '         Run: rustup toolchain install stable-x86_64-pc-windows-msvc'
    Info '              rustup default stable-x86_64-pc-windows-msvc'
}

Step '[2/6] official SDK at the sibling path'
if (Test-Path (Join-Path $script:sdk 'Cargo.toml')) {
    Info 'already present, reusing it (this script never modifies the SDK)'
} else {
    if (Test-Path $script:sdk) { Fail 2 "$script:sdk exists but is not the SDK (no Cargo.toml)" }
    Info "cloning $script:sdkUrl"
    & git clone $script:sdkUrl $script:sdk
    if ($LASTEXITCODE -ne 0) { Fail 2 'git clone of zectrix-local-push-sdk failed (network/proxy?)' }
}
if (-not (Test-Path (Join-Path $script:sdk 'Cargo.toml'))) { Fail 2 'SDK clone looks incomplete' }

Step '[3/6] build'
$env:CMAKE_POLICY_VERSION_MINIMUM = '3.5'
Push-Location $script:repo
& cargo build --locked --release
if ($LASTEXITCODE -ne 0) { Pop-Location; Fail 3 'cargo build failed (see messages above)' }

Step '[4/6] tests'
if ($SkipTests) {
    Info 'skipped (-SkipTests)'
} else {
    & cargo test --locked --release
    if ($LASTEXITCODE -ne 0) { Pop-Location; Fail 4 'cargo test failed (see messages above)' }
}
Pop-Location

Step '[5/6] verify'
$exe = Join-Path $script:repo 'target\release\ai-desktop-pet.exe'
if (-not (Test-Path $exe)) { Fail 5 "exe not found: $exe" }
Info ("exe        : {0} ({1:N1} MB)" -f $exe, ((Get-Item $exe).Length / 1MB))
& $exe where
if ($LASTEXITCODE -ne 0) { Fail 5 'the exe cannot report its data directory' }

# Probe the port with a raw socket instead of Invoke-WebRequest: IWR draws a
# progress bar that overwrites our own lines (the log ends up looking like
# ".../DONE"), and it is much slower for a localhost poll.
function Test-Port([int]$p) {
    $client = New-Object System.Net.Sockets.TcpClient
    try {
        $iar = $client.BeginConnect('127.0.0.1', $p, $null, $null)
        if (-not $iar.AsyncWaitHandle.WaitOne(400)) { return $false }
        $client.EndConnect($iar)
        return $true
    } catch {
        return $false
    } finally {
        $client.Close()
    }
}

function Wait-Dashboard([int]$seconds) {
    $deadline = (Get-Date).AddSeconds($seconds)
    while ((Get-Date) -lt $deadline) {
        if (Test-Port $script:port) { return $true }
        Start-Sleep -Milliseconds 700
    }
    return $false
}

if ($DeviceIp -ne '') {
    Step 'device'
    Info "checking $DeviceIp"
    & $exe check --target $DeviceIp
    if ($LASTEXITCODE -ne 0) {
        Fail 6 'device check failed: same LAN? right IP? "Settings > Network sync > keep Wi-Fi in standby" on? another program holding the device?'
    }
    Info 'pushing one frame'
    # The firmware keeps the single connection for a few seconds after a clean
    # close (measured: Busy at t+0, accepted at t+8), so do not push back to
    # back with the check above.
    Start-Sleep -Seconds 8
    & $exe push --target $DeviceIp
    if ($LASTEXITCODE -ne 0) {
        Info 'device may still hold the lease, retrying once after 8s'
        Start-Sleep -Seconds 8
        & $exe push --target $DeviceIp
        if ($LASTEXITCODE -ne 0) { Fail 6 'push failed twice: device busy or unreachable' }
    }
}

if ($Auto) {
    Step '[6/6] install and start'
    # `autostart on` does the whole install step itself: copies the exe to
    # %LOCALAPPDATA%\zectrix-ai-desktop-pet\bin, writes the login entry,
    # registers the scheduled task and starts the watchdog.
    $onArgs = @('autostart', 'on')
    if ($DeviceIp -ne '') { $onArgs += @('--target', $DeviceIp) }
    & $exe @onArgs
    if ($LASTEXITCODE -ne 0) { Fail 7 'autostart on failed (see messages above)' }

    $installed = Join-Path $env:LOCALAPPDATA 'zectrix-ai-desktop-pet\bin\ai-desktop-pet.exe'
    if (-not (Test-Path $installed)) { Fail 7 "installed copy not found: $installed" }
    Info "installed  : $installed"

    Info 'waiting for the dashboard...'
    if (Wait-Dashboard 45) {
        Info "dashboard  : $($script:dashboard)"
    } else {
        # Not fatal: the watchdog may need another scheduled-task tick on a busy
        # machine. The link is printed so the user can retry in a moment.
        Write-Host ''
        Write-Host 'Dashboard did not answer within 45s.' -ForegroundColor Yellow
        Write-Host "Open $($script:dashboard) in a few seconds; if it stays offline, check:" -ForegroundColor Yellow
        Write-Host "  & `"$installed`" autostart status"
        Write-Host "  Get-Content `"$env:LOCALAPPDATA\zectrix-ai-desktop-pet\watch.log`" -Tail 20"
    }

    if (-not $NoBrowser -and (Wait-Dashboard 5)) {
        try { Start-Process $script:dashboard } catch { }
    }
}

Write-Host ''
Write-Host 'DONE' -ForegroundColor Green
Info "exe     : $exe"
if ($Auto) {
    Info 'state   : installed, autostart enabled, watchdog running'
    Info "open    : $($script:dashboard)"
    Info 'uninstall: run the installed exe with "autostart off"'
    Info "           $env:LOCALAPPDATA\zectrix-ai-desktop-pet\bin\ai-desktop-pet.exe"
} else {
    Info 'next    : rerun with -Auto to install, enable autostart and open the dashboard'
    Info '          (or, manually: autostart on --target <IP> / watch)'
}
if ($DeviceIp -eq '') {
    Info 'device  : not touched. Pass -DeviceIp <IP> to check, push and remember the target.'
}
exit 0
