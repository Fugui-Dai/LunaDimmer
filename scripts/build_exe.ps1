param(
    [switch]$NoPause
)

$ErrorActionPreference = "Stop"

$Root = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
Set-Location $Root

# Enable ANSI Virtual Terminal processing on Windows 10/11 consoles
$script:UseAnsi = $false
try {
    if (-not [Console]::IsOutputRedirected) {
        $vtType = @"
using System;
using System.Runtime.InteropServices;
public static class LunaVtConsole {
    [DllImport("kernel32.dll", SetLastError = true)]
    public static extern IntPtr GetStdHandle(int nStdHandle);
    [DllImport("kernel32.dll", SetLastError = true)]
    public static extern bool GetConsoleMode(IntPtr hConsoleHandle, out uint lpMode);
    [DllImport("kernel32.dll", SetLastError = true)]
    public static extern bool SetConsoleMode(IntPtr hConsoleHandle, uint dwMode);
}
"@
        Add-Type -TypeDefinition $vtType -ErrorAction Stop
        $handle = [LunaVtConsole]::GetStdHandle(-11)
        [uint32]$mode = 0
        if ([LunaVtConsole]::GetConsoleMode($handle, [ref]$mode)) {
            $script:UseAnsi = [LunaVtConsole]::SetConsoleMode($handle, ($mode -bor 0x0004))
        }
    }
} catch {
    $script:UseAnsi = $false
}

$ESC = [char]27
function C-Reset { if ($script:UseAnsi) { return "$ESC[0m" } return "" }
function C-Bold  { if ($script:UseAnsi) { return "$ESC[1m" } return "" }
function C-Dim   { if ($script:UseAnsi) { return "$ESC[90m" } return "" }
function C-Cyan  { if ($script:UseAnsi) { return "$ESC[96m" } return "" }
function C-Blue  { if ($script:UseAnsi) { return "$ESC[94m" } return "" }
function C-Green { if ($script:UseAnsi) { return "$ESC[92m" } return "" }
function C-Amber { if ($script:UseAnsi) { return "$ESC[93m" } return "" }
function C-Red   { if ($script:UseAnsi) { return "$ESC[91m" } return "" }

$script:LastLineLen = 0
$script:Stopwatch = [System.Diagnostics.Stopwatch]::StartNew()
$script:Frames = @("|", "/", "-", "\")
$script:FrameIdx = 0
$script:IsInteractive = $false
try { $script:IsInteractive = -not [Console]::IsOutputRedirected } catch { $script:IsInteractive = $false }

function Format-Elapsed {
    $t = $script:Stopwatch.Elapsed
    return ("{0:00}:{1:00}" -f [int][Math]::Floor($t.TotalMinutes), $t.Seconds)
}

function Format-Bar {
    param([int]$Percent, [int]$Width = 24)
    if ($Percent -lt 0) { $Percent = 0 }
    if ($Percent -gt 100) { $Percent = 100 }
    $filled = [int][Math]::Round(($Percent / 100.0) * $Width)
    if ($filled -gt $Width) { $filled = $Width }
    $empty = $Width - $filled
    $fillStr = if ($filled -gt 0) { ("=" * ($filled - 1)) + ">" } else { "" }
    if ($Percent -eq 100) { $fillStr = "=" * $Width }
    $emptyStr = "-" * $empty
    return (C-Cyan) + "[" + (C-Green) + $fillStr + (C-Dim) + $emptyStr + (C-Cyan) + "]" + (C-Reset)
}

function Clear-LiveLine {
    if ($script:IsInteractive -and $script:LastLineLen -gt 0) {
        [Console]::Write("`r" + (" " * $script:LastLineLen) + "`r")
        $script:LastLineLen = 0
    }
}

function Write-LiveStatus {
    param([int]$Percent, [string]$Step, [string]$Detail)
    if (-not $script:IsInteractive) { return }
    $frame = $script:Frames[$script:FrameIdx % $script:Frames.Count]
    $script:FrameIdx++
    $elapsed = Format-Elapsed
    $maxDetail = 44
    try {
        $winW = [Console]::WindowWidth
        if ($winW -gt 60) {
            $maxDetail = [Math]::Max(18, $winW - 56)
        }
    } catch { }
    if ($Detail.Length -gt $maxDetail) {
        $Detail = $Detail.Substring(0, $maxDetail - 3) + "..."
    }
    $bar = Format-Bar -Percent $Percent -Width 20
    $plain = ("  {0} [{1}] {2,3}%  {3}  {4}  {5}" -f $frame, $elapsed, $Percent, $Step, $Detail, "").TrimEnd()
    $line = ("  {0}{1}{2} {3}[{4}]{2} {5}{6,3}%{2} {7} {8}{9}{2}" -f (C-Cyan), $frame, (C-Reset), (C-Dim), $elapsed, (C-Bold), $Percent, $bar, (C-Dim), $Detail)
    $pad = if ($script:LastLineLen -gt $plain.Length) { " " * ($script:LastLineLen - $plain.Length) } else { "" }
    [Console]::Write("`r" + $line + $pad)
    $script:LastLineLen = [Math]::Max($plain.Length, $Detail.Length + 54)
}

function Write-StepDone {
    param([string]$Index, [string]$Title, [string]$Note)
    Clear-LiveLine
    $tag = (C-Green) + "OK" + (C-Reset)
    Write-Host ("  [{0}] {1}{2}{3}  {4}{5}{3}" -f $tag, (C-Bold), ("{0} {1}" -f $Index, $Title), (C-Reset), (C-Dim), $Note)
}

function Write-StepFail {
    param([string]$Index, [string]$Title, [string]$Note)
    Clear-LiveLine
    $tag = (C-Red) + "XX" + (C-Reset)
    Write-Host ("  [{0}] {1}{2}{3}  {4}{5}{3}" -f $tag, (C-Red), ("{0} {1}" -f $Index, $Title), (C-Reset), (C-Dim), $Note)
}

function Write-Rule {
    Write-Host ((C-Dim) + "  " + ("-" * 60) + (C-Reset))
}

function Pause-IfNeeded {
    if (-not $NoPause) {
        Write-Host ""
        Write-Host -NoNewline ((C-Dim) + "  Press any key to exit..." + (C-Reset))
        try {
            $null = [Console]::ReadKey($true)
        } catch {
            Read-Host | Out-Null
        }
        Write-Host ""
    }
}

function Fail-Build {
    param([string]$StepIndex, [string]$StepName, [string]$Message, [string[]]$TailLines)
    Write-StepFail -Index $StepIndex -Title $StepName -Note $Message
    Write-Host ""
    if ($TailLines -and $TailLines.Count -gt 0) {
        Write-Rule
        Write-Host ("  " + (C-Red) + (C-Bold) + "Build log tail:" + (C-Reset))
        foreach ($l in $TailLines) {
            Write-Host ("    " + (C-Dim) + $l + (C-Reset))
        }
        Write-Rule
        Write-Host ""
    }
    Write-Host ("  " + (C-Red) + (C-Bold) + "BUILD FAILED" + (C-Reset) + (C-Dim) + "  after " + (Format-Elapsed) + (C-Reset))
    Pause-IfNeeded
    exit 1
}

# Read project version cleanly from version.json
$version = "1.0.0"
$manifestSha = ""
$versionPath = Join-Path $Root "version.json"
if (Test-Path $versionPath) {
    try {
        $manifest = Get-Content -Raw -Encoding UTF8 $versionPath | ConvertFrom-Json
        if ($manifest.version) { $version = [string]$manifest.version }
        if ($manifest.sha256) { $manifestSha = ([string]$manifest.sha256).Trim().ToLower() }
    } catch { }
}

# Header Banner
if ($script:IsInteractive) {
    try { Clear-Host } catch { }
}
Write-Host ""
Write-Rule
Write-Host ("  " + (C-Cyan) + (C-Bold) + "LUNA DIMMER" + (C-Reset) + (C-Dim) + "  |  " + (C-Reset) + (C-Bold) + ("Release Builder v{0}" -f $version) + (C-Reset))
Write-Host ("  " + (C-Dim) + "Windows 10/11 Single-File Portable Executable (+crt-static)" + (C-Reset))
Write-Rule
Write-Host ""

# Step 1/4: Preflight & workspace integrity
Write-LiveStatus -Percent 2 -Step "1/4" -Detail "Checking toolchain & workspace..."

$cargoBin = Join-Path $env:USERPROFILE ".cargo\bin"
if (Test-Path (Join-Path $cargoBin "cargo.exe")) {
    $env:PATH = "$cargoBin;$env:PATH"
}
if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {
    Fail-Build "1/4" "Preflight" "cargo not found. Install Rust from https://rustup.rs/"
}
if (-not (Get-Command npm -ErrorAction SilentlyContinue)) {
    Fail-Build "1/4" "Preflight" "npm not found. Install Node.js 20+ first."
}

# Fail fast before a multi-minute compile if LunaDimmer.exe is locked by a running instance
$running = Get-Process -Name "LunaDimmer" -ErrorAction SilentlyContinue
if ($running) {
    Fail-Build "1/4" "Preflight" "LunaDimmer.exe is running. Exit from tray first, then retry."
}

# Detect missing node_modules or dangling workspace junctions after folder rename
$needsNpmInstall = -not (Test-Path (Join-Path $Root "node_modules"))
if (-not $needsNpmInstall) {
    $scopeDir = Join-Path $Root "node_modules\@luna"
    if (-not (Test-Path $scopeDir)) {
        $needsNpmInstall = $true
    } else {
        $expectedLinks = @{
            "desktop" = (Join-Path $Root "apps\desktop")
            "i18n"    = (Join-Path $Root "packages\luna-i18n")
            "tokens"  = (Join-Path $Root "packages\luna-tokens")
            "ui"      = (Join-Path $Root "packages\luna-ui")
            "web"     = (Join-Path $Root "apps\web")
        }
        foreach ($name in $expectedLinks.Keys) {
            $linkPath = Join-Path $scopeDir $name
            if (-not (Test-Path $linkPath)) {
                $needsNpmInstall = $true
                break
            }
            $item = Get-Item -Force $linkPath -ErrorAction SilentlyContinue
            if ($item -and $item.Target) {
                $target = ($item.Target | Select-Object -First 1).TrimEnd("\")
                $expect = $expectedLinks[$name].TrimEnd("\")
                if ($target -ine $expect) {
                    $needsNpmInstall = $true
                    break
                }
            }
        }
    }
}

if ($needsNpmInstall) {
    Write-LiveStatus -Percent 6 -Step "1/4" -Detail "Repairing workspace dependencies..."
    & cmd /c "npm install --prefer-offline --no-audit --no-fund" *> $null
    if ($LASTEXITCODE -ne 0) {
        Fail-Build "1/4" "Preflight" "npm install failed."
    }
    Write-StepDone -Index "1/4" -Title "Preflight" -Note "Toolchain OK, workspace links repaired"
} else {
    Write-StepDone -Index "1/4" -Title "Preflight" -Note "Toolchain & workspace links verified"
}

# Step 2/4: Build embedded UI + native Rust release EXE with live progress
$env:RUSTFLAGS = "-C target-feature=+crt-static"
$logLines = New-Object System.Collections.Generic.Queue[string]
$maxLogLines = 80
$pct = 12
$detail = "Starting Tauri release bundler..."
$compiledCount = 0
$estimatedCrates = 28
$sawLto = $false
$phaseLabel = "frontend"

$tempLog = Join-Path $env:TEMP ("luna_build_" + [Guid]::NewGuid().ToString("N") + ".log")
$errLog  = Join-Path $env:TEMP ("luna_build_" + [Guid]::NewGuid().ToString("N") + ".err.log")

$psi = New-Object System.Diagnostics.ProcessStartInfo
$psi.FileName = "cmd.exe"
$psi.Arguments = "/c npx --no-install tauri build --no-bundle > `"$tempLog`" 2> `"$errLog`""
$psi.WorkingDirectory = $Root
$psi.UseShellExecute = $false
$psi.CreateNoWindow = $true

$proc = New-Object System.Diagnostics.Process
$proc.StartInfo = $psi
$null = $proc.Start()

$lastOutOffset = [long]0
$lastErrOffset = [long]0

function Consume-LogFile {
    param([string]$Path, [ref]$Offset)
    if (-not (Test-Path $Path)) { return }
    try {
        $fs = [System.IO.File]::Open($Path, [System.IO.FileMode]::Open, [System.IO.FileAccess]::Read, [System.IO.FileShare]::ReadWrite)
        try {
            if ($fs.Length -le $Offset.Value) { return }
            $null = $fs.Seek($Offset.Value, [System.IO.SeekOrigin]::Begin)
            $sr = New-Object System.IO.StreamReader($fs, [System.Text.Encoding]::UTF8)
            $chunk = $sr.ReadToEnd()
            $Offset.Value = $fs.Position
        } finally {
            $fs.Close()
        }
    } catch {
        return
    }
    if (-not $chunk) { return }
    $lines = $chunk -split "`r?`n"
    foreach ($raw in $lines) {
        $line = $raw.Trim()
        if (-not $line) { continue }
        # Strip ANSI escape codes from tool output
        $clean = [regex]::Replace($line, "$ESC\[[0-9;]*[A-Za-z]", "")
        $script:logLines.Enqueue($clean)
        while ($script:logLines.Count -gt $script:maxLogLines) {
            $null = $script:logLines.Dequeue()
        }
        if ($clean -match "vite v|building for production") {
            $script:phaseLabel = "frontend"
            $script:detail = "Bundling desktop UI (Vite)..."
            if ($script:pct -lt 16) { $script:pct = 16 }
        } elseif ($clean -match "modules transformed") {
            $script:detail = "Optimizing frontend assets..."
            if ($script:pct -lt 20) { $script:pct = 20 }
        } elseif ($clean -match "built in ") {
            $script:phaseLabel = "rust"
            $script:detail = "UI embedded, compiling native crates..."
            if ($script:pct -lt 24) { $script:pct = 24 }
        } elseif ($clean -match "Compiling\s+([^\s]+)\s+v([^\s]+)") {
            $crate = $Matches[1]
            $script:compiledCount++
            if ($crate -eq "luna-app") {
                $script:sawLto = $true
                $script:detail = "Linking & LTO optimizing LunaDimmer.exe..."
                if ($script:pct -lt 82) { $script:pct = 82 }
            } else {
                $script:detail = ("Compiling {0}..." -f $crate)
                $calc = 24 + [int][Math]::Min(54, ($script:compiledCount / [double]$script:estimatedCrates) * 54)
                if ($calc -gt $script:pct) { $script:pct = $calc }
            }
        } elseif ($clean -match "Finished\s+``?release") {
            $script:detail = "Native release binary finished"
            if ($script:pct -lt 90) { $script:pct = 90 }
        }
    }
}

$pulseTick = 0
while (-not $proc.HasExited) {
    Consume-LogFile -Path $tempLog -Offset ([ref]$lastOutOffset)
    Consume-LogFile -Path $errLog  -Offset ([ref]$lastErrOffset)
    # Gentle asymptotic progress nudge while heavy LTO link runs silently
    $pulseTick++
    if ($sawLto -and ($pulseTick % 25 -eq 0) -and $pct -lt 89) {
        $pct++
    }
    Write-LiveStatus -Percent $pct -Step "2/4" -Detail $detail
    Start-Sleep -Milliseconds 120
}

$proc.WaitForExit()
Consume-LogFile -Path $tempLog -Offset ([ref]$lastOutOffset)
Consume-LogFile -Path $errLog  -Offset ([ref]$lastErrOffset)
$exitCode = $proc.ExitCode

Remove-Item -Force -ErrorAction SilentlyContinue $tempLog, $errLog

if ($exitCode -ne 0) {
    $tail = @($logLines.ToArray())
    if ($tail.Count -gt 20) {
        $tail = $tail[($tail.Count - 20)..($tail.Count - 1)]
    }
    Fail-Build "2/4" "Build" ("tauri build exited with code {0}" -f $exitCode) $tail
}

Write-StepDone -Index "2/4" -Title "Build" -Note ("Embedded UI + Rust release compiled ({0} crates)" -f $compiledCount)

# Step 3/4: Copy EXE to project root
Write-LiveStatus -Percent 93 -Step "3/4" -Detail "Copying LunaDimmer.exe to project root..."
$srcExe = Join-Path $Root "target\release\LunaDimmer.exe"
$dstExe = Join-Path $Root "LunaDimmer.exe"
if (-not (Test-Path $srcExe)) {
    Fail-Build "3/4" "Package" "Missing target\release\LunaDimmer.exe"
}
try {
    Copy-Item -Path $srcExe -Destination $dstExe -Force -ErrorAction Stop
} catch {
    Fail-Build "3/4" "Package" "Failed to copy LunaDimmer.exe. Close running instance and retry."
}
Write-StepDone -Index "3/4" -Title "Package" -Note "Copied to project root (LunaDimmer.exe)"

# Step 4/4: Verify size budget & SHA-256
Write-LiveStatus -Percent 98 -Step "4/4" -Detail "Verifying size budget & SHA-256..."
$fileInfo = Get-Item $dstExe
$sizeBytes = $fileInfo.Length
$sizeMB = [Math]::Round($sizeBytes / 1MB, 2)
$budgetBytes = 12 * 1024 * 1024
$sha256 = (Get-FileHash $dstExe -Algorithm SHA256).Hash.ToLower()
$sizeStatus = if ($sizeBytes -le $budgetBytes) { "OK <= 12 MB" } else { "OVER 12 MB!" }
$sizeColor = if ($sizeBytes -le $budgetBytes) { C-Green } else { C-Amber }

if ($manifestSha -and $sha256 -eq $manifestSha) {
    $hashNote = (C-Green) + " (matches version.json)" + (C-Reset)
} elseif ($manifestSha) {
    $hashNote = (C-Amber) + " (differs from version.json)" + (C-Reset)
} else {
    $hashNote = ""
}

Write-StepDone -Index "4/4" -Title "Verify" -Note ("SHA-256 computed, budget " + $sizeStatus)

# Summary Card
Write-Host ""
Write-Rule
Write-Host ("  " + (C-Green) + (C-Bold) + "BUILD SUCCEEDED" + (C-Reset) + (C-Dim) + ("   total time {0}" -f (Format-Elapsed)) + (C-Reset))
Write-Rule
Write-Host ("  " + (C-Dim) + "Output  : " + (C-Reset) + (C-Bold) + $dstExe + (C-Reset))
Write-Host ("  " + (C-Dim) + "Version : " + (C-Reset) + "v" + $version)
Write-Host ("  " + (C-Dim) + "Size    : " + (C-Reset) + ("{0} MB ({1:N0} bytes)  " -f $sizeMB, $sizeBytes) + $sizeColor + "[" + $sizeStatus + "]" + (C-Reset))
Write-Host ("  " + (C-Dim) + "SHA-256 : " + (C-Reset) + (C-Cyan) + $sha256 + (C-Reset) + $hashNote)
Write-Rule
Pause-IfNeeded
exit 0
