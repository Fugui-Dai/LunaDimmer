param(
    [switch]$NoPause
)

$ErrorActionPreference = "Stop"

try {
    [Console]::OutputEncoding = [System.Text.Encoding]::UTF8
    $OutputEncoding = [System.Text.Encoding]::UTF8
} catch { }

$Root = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
Set-Location $Root

# Fast ANSI detection: avoid slow Add-Type (csc.exe) compilation on modern terminals
$script:UseAnsi = $false
try {
    if (-not [Console]::IsOutputRedirected) {
        if ($env:WT_SESSION -or $env:TERM_PROGRAM -or $env:ConEmuANSI -eq "ON" -or $PSVersionTable.PSVersion.Major -ge 7) {
            $script:UseAnsi = $true
        } else {
            # Legacy Win10 conhost: show instant status before compiling tiny VT helper
            [Console]::Write("  (enabling console colors...)`r")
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
function C-Soft  { if ($script:UseAnsi) { return "$ESC[2;38;5;109m" } return "" }
function C-SoftDot { if ($script:UseAnsi) { return "$ESC[2;38;5;146m" } return "" }

$script:LastLineLen = 0
$script:LastSubLen = 0
$script:HasTwoLines = $false
$script:Stopwatch = [System.Diagnostics.Stopwatch]::StartNew()
$script:Frames = @("|", "/", "-", "\")
$script:FrameIdx = 0
$script:FlavorIdx = 0
$script:LastFlavorTick = -999
$script:GeneralDeck = @()
$script:LtoDeck = @()
$script:LastQuoteShown = ""
$script:GeneralQuotes = @(
    "难的交给我，你先靠在椅背上放松一下肩膀...",
    "喝口温水吧，屏幕很快就会变得更温柔了~",
    "别盯着进度条啦，往窗外看 20 秒，眼睛会感谢你。",
    "Rust 正在举铁（优化编译），风扇响一点是它在努力。",
    "编译时摸一下鱼不算偷懒，这叫合规等待。",
    "程序员三大错觉之一：这包很快编完...不过这次真快了！",
    "正在给每一颗像素悄悄戴上防蓝光小墨镜...",
    "好消息：目前零报错。坏消息：你该眨眨眼啦！",
    "正在哄前端和底层好好相处，它们今天配合得不错。",
    "电脑风扇：我真没摸鱼，是 LLVM 太能吃了。",
    "能跑起来的代码就是好代码，何况这份还能护眼。",
    "警告：本脚本不包含任何收费弹窗，请放心发呆。",
    "改一行就好——著名开发者的遗言（这次真没骗你）。",
    "正在把 bug 关进小黑屋，顺便给界面抛了个光。",
    "Ctrl+C 救不了发际线，但 Luna Dimmer 能救眼睛。",
    "听见风扇起飞了吗？那是性能正在往 exe 里灌呢。",
    "零安装、零捆绑、纯本地，连广告位都懒得留。",
    "在别人的电脑上看缘分，在这儿：稳如老狗。",
    "编译期间建议：伸个懒腰，别当低头族~",
    "每一行代码都在安静干活，你负责帅气地等它完事。"
)
$script:LtoQuotes = @(
    "快到终点啦！正在做最终 LTO 瘦身，让 exe 又小又快。",
    "最后这一步最费力，交给我扛，你伸个懒腰等好消息~",
    "正在把崩溃守护焊进主程序里，异常退出也要还原屏幕。",
    "别急，我没卡住，只是在把体积稳稳压在 12MB 以下！",
    "终点就在前面，泡好的茶差不多刚好凉到能喝啦~",
    "LTO 优化中：正在把多余的脂肪字节一个个请出门。",
    "传说中盯着 88% 看三秒它就会动...再试一次？",
    "冲刺阶段！马上给你交一份单文件便携的漂亮答卷。"
)
$script:CurrentQuote = $script:GeneralQuotes[0]
$script:IsInteractive = $false
try { $script:IsInteractive = -not [Console]::IsOutputRedirected } catch { $script:IsInteractive = $false }

function New-ShuffledDeck {
    param([string[]]$Pool, [string]$AvoidFirst)
    $copy = @($Pool)
    # Fisher-Yates shuffle
    for ($i = $copy.Count - 1; $i -gt 0; $i--) {
        $j = Get-Random -Minimum 0 -Maximum ($i + 1)
        $tmp = $copy[$i]
        $copy[$i] = $copy[$j]
        $copy[$j] = $tmp
    }
    if ($copy.Count -gt 1 -and $copy[0] -eq $AvoidFirst) {
        $swap = $copy[0]
        $copy[0] = $copy[$copy.Count - 1]
        $copy[$copy.Count - 1] = $swap
    }
    return ,$copy
}

function Pick-NextQuote {
    param([bool]$InLto)
    if ($InLto) {
        if ($script:LtoDeck.Count -eq 0) {
            $script:LtoDeck = New-ShuffledDeck -Pool $script:LtoQuotes -AvoidFirst $script:LastQuoteShown
        }
        $next = $script:LtoDeck[0]
        if ($script:LtoDeck.Count -gt 1) {
            $script:LtoDeck = @($script:LtoDeck[1..($script:LtoDeck.Count - 1)])
        } else {
            $script:LtoDeck = @()
        }
    } else {
        if ($script:GeneralDeck.Count -eq 0) {
            $script:GeneralDeck = New-ShuffledDeck -Pool $script:GeneralQuotes -AvoidFirst $script:LastQuoteShown
        }
        $next = $script:GeneralDeck[0]
        if ($script:GeneralDeck.Count -gt 1) {
            $script:GeneralDeck = @($script:GeneralDeck[1..($script:GeneralDeck.Count - 1)])
        } else {
            $script:GeneralDeck = @()
        }
    }
    $script:LastQuoteShown = $next
    return $next
}

function Get-DisplayWidth {
    param([string]$Text)
    $w = 0
    foreach ($ch in $Text.ToCharArray()) {
        $code = [int]$ch
        if ($code -ge 0x2E80) { $w += 2 } else { $w += 1 }
    }
    return $w
}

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
    if (-not $script:IsInteractive) { return }
    if ($script:HasTwoLines) {
        $blank1 = " " * [Math]::Max($script:LastLineLen, 8)
        $blank2 = " " * [Math]::Max($script:LastSubLen, 8)
        [Console]::Write("`r" + $blank2 + "$ESC[1A`r" + $blank1 + "`r")
        $script:HasTwoLines = $false
        $script:LastLineLen = 0
        $script:LastSubLen = 0
    } elseif ($script:LastLineLen -gt 0) {
        [Console]::Write("`r" + (" " * $script:LastLineLen) + "`r")
        $script:LastLineLen = 0
    }
}

function Write-LiveStatus {
    param([int]$Percent, [string]$Step, [string]$Detail, [switch]$ShowFlavor, [bool]$InLto = $false)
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
    $plain = ("  {0} [{1}] {2,3}%  {3}  {4}" -f $frame, $elapsed, $Percent, ("[=" * 1), $Detail)
    $line = ("  {0}{1}{2} {3}[{4}]{2} {5}{6,3}%{2} {7} {8}{9}{2}" -f (C-Cyan), $frame, (C-Reset), (C-Dim), $elapsed, (C-Bold), $Percent, $bar, (C-Dim), $Detail)
    $lineW = [Math]::Max(56, $Detail.Length + 46)
    $pad = if ($script:LastLineLen -gt $lineW) { " " * ($script:LastLineLen - $lineW) } else { "" }

    if ($ShowFlavor -and $script:UseAnsi) {
        $secNow = [int][Math]::Floor($script:Stopwatch.Elapsed.TotalSeconds)
        if ($secNow - $script:LastFlavorTick -ge 4) {
            $script:LastFlavorTick = $secNow
            $script:CurrentQuote = Pick-NextQuote -InLto $InLto
        }
        $subPlain = "      . " + $script:CurrentQuote
        $subW = Get-DisplayWidth -Text $subPlain
        $subPad = if ($script:LastSubLen -gt $subW) { " " * ($script:LastSubLen - $subW) } else { "" }
        $subLine = "      " + (C-SoftDot) + ". " + (C-Reset) + (C-Soft) + $script:CurrentQuote + (C-Reset) + $subPad

        if ($script:HasTwoLines) {
            [Console]::Write("$ESC[1A`r" + $line + $pad + "`n`r" + $subLine)
        } else {
            [Console]::Write("`r" + $line + $pad + "`n`r" + $subLine)
            $script:HasTwoLines = $true
        }
        $script:LastLineLen = $lineW
        $script:LastSubLen = $subW
    } else {
        [Console]::Write("`r" + $line + $pad)
        $script:LastLineLen = $lineW
    }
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
    # Clear stale keys typed during the build so the summary stays visible
    try {
        if (-not [Console]::IsInputRedirected) {
            while ([Console]::KeyAvailable) {
                $null = [Console]::ReadKey($true)
            }
        }
    } catch { }
    if (-not $NoPause) {
        Write-Host ""
        Write-Host -NoNewline ((C-Dim) + "  Press Enter to exit..." + (C-Reset))
        try {
            $null = Read-Host
        } catch { }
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

try {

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
    Write-LiveStatus -Percent $pct -Step "2/4" -Detail $detail -ShowFlavor -InLto $sawLto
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
} catch {
    Fail-Build "ERR" "Unexpected" ($_.Exception.Message) @()
}
Pause-IfNeeded
exit 0
