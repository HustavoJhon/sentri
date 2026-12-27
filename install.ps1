<#
SENTRI installer for Windows (PowerShell 5.1 or 7).

  irm https://raw.githubusercontent.com/HustavoJhon/sentri/main/install.ps1 | iex
  .\install.ps1 -Help                     # from a clone of the repository
  & ([scriptblock]::Create((irm <url>))) -Update     # options with irm

Installs sentri.exe for the current user (no administrator rights) in
%LOCALAPPDATA%\Programs\sentri\bin, verifies its SHA-256 checksum, offers to
put that directory on the user PATH (only with your consent) and checks that
it runs. Configuration (%APPDATA%\sentri), data and cache
(%LOCALAPPDATA%\sentri) are never touched unless -Uninstall is combined with
an explicit -Purge* switch. Linux, macOS and Termux use install.sh instead.

This file is plain ASCII on purpose: Windows PowerShell 5.1 reads scripts
without a byte order mark in the legacy code page.
#>

[CmdletBinding()]
param(
    [ValidateSet('auto', 'release', 'source')]
    [string]$Method = 'auto',
    [string]$Tag = '',
    [string]$InstallDir = '',
    [string]$SourceDir = '',
    [switch]$Update,
    [switch]$AddToPath,
    [switch]$NoModifyPath,
    [switch]$NoAnimation,
    [switch]$NoColor,
    [switch]$Quiet,
    [switch]$Uninstall,
    [switch]$PurgeConfig,
    [switch]$PurgeData,
    [switch]$PurgeCache,
    [switch]$Purge,
    [switch]$Yes,
    [switch]$Help
)

$MethodGiven = $PSBoundParameters.ContainsKey('Method')
$SentriRepo = 'HustavoJhon/sentri'
$Target = 'x86_64-pc-windows-msvc'
$MinRustMinor = 89 # rust-version in Cargo.toml (1.89)

# Exit codes, the same as install.sh (documented in docs/installation.md).
$E_FAIL = 1; $E_USAGE = 2; $E_UNSUPPORTED = 3; $E_DOWNLOAD = 4
$E_CHECKSUM = 5; $E_BUILD = 6; $E_VERIFY = 7; $E_INTERRUPTED = 130

function Show-Usage {
    [Console]::Out.Write(@'
SENTRI installer for Windows

Usage: install.ps1 [options]

Install
  -Method <auto|release|source>
                    auto (default): the published build; run from a clone
                    with Rust installed, auto builds that clone instead.
  -Tag <vX.Y.Z>     Published release to install (default: the latest).
  -InstallDir <dir> Where to put sentri.exe
                    (default: %LOCALAPPDATA%\Programs\sentri\bin).
  -SourceDir <dir>  Build this checkout instead of cloning the repository.
  -Update           Reinstall with the method and directory used last time.
  -AddToPath        Add the directory to the user PATH without asking.
  -NoModifyPath     Never change PATH; print what to add.

Output
  -NoAnimation      Skip the intro animation (also SENTRI_NO_ANIMATION=1).
  -NoColor          Plain text (also NO_COLOR=1).
  -Quiet            Only errors and the final result.

Uninstall
  -Uninstall        Remove sentri.exe, the PATH entry this installer added
                    and its install record. Keeps configuration, database
                    and cache unless one of these is also given:
  -PurgeConfig      Also delete the configuration (%APPDATA%\sentri).
  -PurgeData        Also delete the data directory (database, logs).
  -PurgeCache       Also delete the cache directory (images).
  -Purge            All three.
                    Deleting asks for confirmation first.
  -Yes              Confirm deleting without asking (for scripts).

  -Help             Show this help.

Environment: NO_COLOR, CI, SENTRI_NO_ANIMATION, SENTRI_INSTALL_RELEASES_URL.

'@)
}

# ------------------------------------------------------------ terminal

$script:OnWindows = ($PSVersionTable.PSEdition -eq 'Desktop') -or ($IsWindows -eq $true)
$script:IsCI = $env:CI -and ($env:CI -ne 'false') -and ($env:CI -ne '0')
$script:Interactive = [Environment]::UserInteractive -and -not [Console]::IsOutputRedirected
$script:InputInteractive = $script:Interactive -and -not [Console]::IsInputRedirected -and -not $script:IsCI

# Virtual terminal sequences: Windows Terminal, PowerShell 7, or a console
# host that says it understands them.
$script:Vt = $false
if ($script:Interactive) {
    try { $script:Vt = [bool]$Host.UI.SupportsVirtualTerminal } catch { $script:Vt = $false }
    if ($env:WT_SESSION -or $env:TERM_PROGRAM) { $script:Vt = $true }
}
$script:UseColor = $script:Vt -and -not $NoColor -and -not $env:NO_COLOR -and ($env:TERM -ne 'dumb')

# Glyphs only when the console writes UTF-8; otherwise ASCII stand-ins.
$script:Unicode = $false
try { $script:Unicode = ([Console]::OutputEncoding.CodePage -eq 65001) } catch { }
function U([int]$code, [string]$ascii) {
    if ($script:Unicode) { return [string][char]$code } else { return $ascii }
}
$S_OK = U 0x2713 'ok'; $S_FAIL = U 0x2717 'x'; $S_WARN = '!'; $S_STEP = U 0x25B8 '>'
$S_DOT = U 0x00B7 '-'; $S_ARROW = U 0x2192 '->'

# Gruvbox Dark in truecolor.
$ESC = [string][char]27
function Rgb([int]$r, [int]$g, [int]$b) {
    if ($script:UseColor) { return "$ESC[38;2;$r;$g;${b}m" } else { return '' }
}
$C_RESET = ''; $C_BOLD = ''
if ($script:UseColor) { $C_RESET = "$ESC[0m"; $C_BOLD = "$ESC[1m" }
$C_FG = Rgb 235 219 178; $C_GRAY = Rgb 146 131 116; $C_BG2 = Rgb 80 73 69
$C_BG3 = Rgb 102 92 84; $C_RED = Rgb 251 73 52; $C_GREEN = Rgb 184 187 38
$C_YELLOW = Rgb 250 189 47; $C_AQUA = Rgb 142 192 124; $C_ORANGE = Rgb 254 128 25

function Out-Line([string]$text) { [Console]::Out.Write($text + [Environment]::NewLine) }
function Say([string]$text) { if (-not $Quiet) { Out-Line $text } }
function Blank { if (-not $Quiet) { Out-Line '' } }

$script:StageNo = 0
$script:Stages = 6
function Stage([string]$title) {
    $script:StageNo++
    if ($Quiet) { return }
    Out-Line ''
    Out-Line ("{0}{1}{2} {3}[{4}/{5}]{2} {6}{7}{2}" -f $C_ORANGE, $S_STEP, $C_RESET, $C_GRAY,
        $script:StageNo, $script:Stages, ($C_BOLD + $C_FG), $title)
}

# A checked fact: Row ok|warn|fail|info <label> <value>.
function Row([string]$kind, [string]$label, [string]$value) {
    if ($Quiet -and $kind -ne 'fail') { return }
    switch ($kind) {
        'ok' { $mark = $S_OK; $color = $C_GREEN }
        'warn' { $mark = $S_WARN; $color = $C_YELLOW }
        'fail' { $mark = $S_FAIL; $color = $C_RED }
        default { $mark = $S_DOT; $color = $C_GRAY }
    }
    Out-Line ("  {0}{1,-2}{2} {3}{4,-10}{2} {5}" -f $color, $mark, $C_RESET, $C_GRAY, $label, $value)
}

function Note([string]$text) { if (-not $Quiet) { Out-Line ("     {0}{1}{2}" -f $C_GRAY, $text, $C_RESET) } }

# A failure the user can act on: never claims success.
class SentriFailure : System.Exception {
    [int]$Code
    [string[]]$Fixes
    SentriFailure([int]$code, [string]$message, [string[]]$fixes) : base($message) {
        $this.Code = $code
        $this.Fixes = $fixes
    }
}

function Fail([int]$code, [string]$what) {
    $fixes = @($args | ForEach-Object { [string]$_ })
    throw [SentriFailure]::new($code, $what, $fixes)
}

function Tilde([string]$path) {
    $userHome = [Environment]::GetFolderPath('UserProfile')
    if ($userHome -and $path.StartsWith($userHome, [StringComparison]::OrdinalIgnoreCase)) {
        return '~' + $path.Substring($userHome.Length)
    }
    return $path
}

# ------------------------------------------------------------ animation

# A radar sweeps the sky around an Observer Ward, signals light up as the
# beam passes them, and the name SENTRI is spelled out beside it. It is only
# a greeting: it runs before any work starts and stands for no progress.
function Show-Intro {
    $frameMs = 45
    if ($env:SENTRI_INSTALL_FRAME_MS -match '^\d+$') { $frameMs = [Math]::Min(200, [int]$env:SENTRI_INSTALL_FRAME_MS) }
    $W = 31; $H = 13; $CX = 15; $CY = 6; $RADIUS = 6; $ASPECT = 2.35
    $FRAMES = 30; $STEP = 2 * [Math]::PI / 17
    $ring = U 0x00B7 '.'; $headGlyph = U 0x25CF '#'; $t1 = U 0x2022 '+'; $t2 = U 0x00B7 '.'
    $blipNew = U 0x25C6 '@'; $blipOld = U 0x25C7 'o'
    $eye = @((U 0x00B7 '.'), (U 0x2022 'o'), (U 0x25C9 '@'))
    $blips = @(@(0.7, 4.2), @(1.9, 2.8), @(2.8, 5.1), @(4.0, 3.6), @(5.3, 4.6), @(3.4, 1.9))
    $name = 'SENTRI'
    $TWO_PI = 2 * [Math]::PI
    # The geometry never changes: work it out once per cell.
    $cellR = New-Object 'double[,]' $H, $W
    $cellTh = New-Object 'double[,]' $H, $W
    $onRing = New-Object 'bool[,]' $H, $W
    $onInner = New-Object 'bool[,]' $H, $W
    for ($y = 0; $y -lt $H; $y++) {
        for ($x = 0; $x -lt $W; $x++) {
            $dx = ($x - $CX) / $ASPECT; $dy = $y - $CY
            $r = [Math]::Sqrt($dx * $dx + $dy * $dy)
            $th = [Math]::Atan2($dy, $dx); if ($th -lt 0) { $th += $TWO_PI }
            # One cell thick whatever the direction, despite tall cells.
            $half = [Math]::Max([Math]::Abs([Math]::Cos($th)) / $ASPECT, [Math]::Abs([Math]::Sin($th))) / 2 + 0.04
            $cellR[$y, $x] = $r; $cellTh[$y, $x] = $th
            $onRing[$y, $x] = [Math]::Abs($r - $RADIUS) -le $half
            $onInner[$y, $x] = [Math]::Abs($r - $RADIUS / 2) -le $half
        }
    }
    $blipAt = @{}
    for ($i = 0; $i -lt $blips.Count; $i++) {
        $bx = $CX + [int][Math]::Floor($blips[$i][1] * [Math]::Cos($blips[$i][0]) * $ASPECT + 0.5)
        $by = $CY + [int][Math]::Floor($blips[$i][1] * [Math]::Sin($blips[$i][0]) + 0.5)
        $blipAt["$by,$bx"] = $blips[$i][0]
    }
    $start = 0
    if ($frameMs -eq 0) { $start = $FRAMES - 1 }
    [Console]::Out.Write("$ESC[?25l")
    try {
        for ($f = $start; $f -lt $FRAMES; $f++) {
            $last = ($f -eq $FRAMES - 1)
            $a = ($f * $STEP) % $TWO_PI; $swept = $f * $STEP
            $sb = New-Object System.Text.StringBuilder
            for ($y = 0; $y -lt $H; $y++) {
                [void]$sb.Append('  ')
                for ($x = 0; $x -lt $W; $x++) {
                    $r = $cellR[$y, $x]
                    $behind = $a - $cellTh[$y, $x]; if ($behind -lt 0) { $behind += $TWO_PI }
                    $ch = ' '; $col = ''
                    if ($y -eq $CY -and $x -eq $CX) {
                        $e = 2; if ($f -lt 5) { $e = 0 } elseif ($f -lt 10) { $e = 1 }
                        $ch = $eye[$e]; $col = $C_YELLOW; if ($e -eq 2) { $col = $C_BOLD + $C_ORANGE }
                    } elseif ($y -eq $CY -and ($x -eq $CX - 1 -or $x -eq $CX + 1) -and $f -ge 14) {
                        # The ward settles: (o)
                        $ch = ')'; if ($x -lt $CX) { $ch = '(' }; $col = $C_ORANGE
                    } elseif ($r -le $RADIUS + 0.6) {
                        $blip = $blipAt["$y,$x"]
                        if ($null -ne $blip -and $swept -ge $blip) {
                            if (($swept - $blip) -lt 1.2 -and -not $last) { $ch = $blipNew; $col = $C_BOLD + $C_YELLOW }
                            else { $ch = $blipOld; $col = $C_ORANGE }
                        } elseif (-not $last -and $r -gt 0.5 -and $r -lt $RADIUS - 0.3 -and $behind -lt 0.16) {
                            $ch = $headGlyph; $col = $C_BOLD + $C_AQUA
                        } elseif (-not $last -and $r -lt $RADIUS - 0.3 -and $behind -lt 0.45) {
                            $ch = $t1; $col = $C_GREEN
                        } elseif (-not $last -and $r -lt $RADIUS - 0.3 -and $behind -lt 0.9) {
                            $ch = $t2; $col = $C_BG3
                        } elseif ($onRing[$y, $x]) {
                            $ch = $ring; $col = $C_GRAY; if ($behind -lt 0.5 -and -not $last) { $col = $C_AQUA }
                        } elseif ($onInner[$y, $x] -and $x % 2 -eq 0) {
                            $ch = $ring; $col = $C_BG2
                        } elseif (($y -eq $CY -and $x % 4 -eq 3) -or ($x -eq $CX -and $y % 2 -eq 0)) {
                            $ch = $ring; $col = $C_BG2
                        }
                    }
                    if ($col) { [void]$sb.Append($col + $ch + $C_RESET) } else { [void]$sb.Append($ch) }
                }
                $txt = ''
                if ($y -eq 4) {
                    $shown = [Math]::Max(0, [Math]::Min(6, $f - 13))
                    for ($i = 1; $i -le $shown; $i++) {
                        $c = $C_FG; if ($i -eq $shown -and -not $last) { $c = $C_YELLOW }
                        $txt += $C_BOLD + $c + $name.Substring($i - 1, 1) + $C_RESET + ' '
                    }
                } elseif ($y -eq 6 -and $f -ge 20) {
                    $txt = "${C_GRAY}observer ward $S_DOT opportunity radar$C_RESET"
                } elseif ($y -eq 8 -and $f -ge 24) {
                    $txt = "${C_AQUA}installer$C_RESET"
                }
                [void]$sb.Append("    $txt$ESC[K`n")
            }
            if ($f -gt $start) { [Console]::Out.Write("$ESC[${H}A") }
            [Console]::Out.Write($sb.ToString())
            if (-not $last) { Start-Sleep -Milliseconds $frameMs }
        }
    } finally {
        [Console]::Out.Write("$ESC[?25h")
    }
}

function Show-Welcome {
    if ($Quiet) { return }
    $cols = 0
    try { $cols = $Host.UI.RawUI.WindowSize.Width } catch { $cols = 0 }
    if (-not $NoAnimation -and -not $env:SENTRI_NO_ANIMATION -and $script:UseColor -and
        -not $script:IsCI -and $cols -ge 72) {
        Out-Line ''
        Show-Intro
    } else {
        Out-Line ''
        Out-Line ("  {0}S E N T R I{1}  {2}observer ward {3} opportunity radar {3} installer{1}" -f
            ($C_BOLD + $C_FG), $C_RESET, $C_GRAY, $S_DOT)
    }
}

# ------------------------------------------------------------ locations

# The directories the `directories` crate gives SENTRI on Windows.
function Get-ConfigDir { Join-Path $env:APPDATA 'sentri' }
function Get-DataDir { Join-Path $env:LOCALAPPDATA 'sentri\data' }
function Get-CacheDir { Join-Path $env:LOCALAPPDATA 'sentri\cache' }
function Get-ReceiptFile { Join-Path (Get-DataDir) 'install.receipt' }
function Get-DefaultInstallDir { Join-Path $env:LOCALAPPDATA 'Programs\sentri\bin' }

function Read-Receipt {
    $file = Get-ReceiptFile
    $map = @{}
    if (Test-Path -LiteralPath $file -PathType Leaf) {
        foreach ($line in Get-Content -LiteralPath $file) {
            if ($line -match '^([a-z_]+)=(.*)$') { $map[$Matches[1]] = $Matches[2] }
        }
    }
    return $map
}

function Write-Receipt([string]$method, [string]$version, [string]$bin, [string]$source, [bool]$pathAdded) {
    $file = Get-ReceiptFile
    $dir = Split-Path -Parent $file
    if (-not (Test-Path -LiteralPath $dir)) { New-Item -ItemType Directory -Force -Path $dir | Out-Null }
    $lines = @(
        '# Written by the SENTRI installer. `sentri doctor` reads it.',
        "method=$method",
        "version=$version",
        "bin=$bin",
        "target=$Target",
        "source=$source",
        "commit=$script:InstallCommit",
        'path_files=',
        "path_user=$([int]$pathAdded)",
        "installed_at=$([DateTime]::UtcNow.ToString('yyyy-MM-ddTHH:mm:ssZ'))"
    )
    $tmp = "$file.tmp"
    [IO.File]::WriteAllLines($tmp, $lines)
    Move-Item -LiteralPath $tmp -Destination $file -Force
}

# ------------------------------------------------------------ PATH

# The user PATH exactly as stored (with %VARIABLES% unexpanded): reading it
# through [Environment] would expand them and writing it back would lose them.
function Get-UserPath {
    $key = Get-Item -LiteralPath 'HKCU:\Environment' -ErrorAction SilentlyContinue
    if (-not $key) { return '' }
    return [string]$key.GetValue('Path', '', 'DoNotExpandEnvironmentNames')
}

function Set-UserPath([string]$value) {
    $kind = 'ExpandString'
    Set-ItemProperty -LiteralPath 'HKCU:\Environment' -Name Path -Value $value -Type $kind
    # Setting any user variable through .NET broadcasts WM_SETTINGCHANGE, so
    # Explorer and new terminals pick up the new PATH without logging out.
    [Environment]::SetEnvironmentVariable('SENTRI_INSTALL_REFRESH', '1', 'User')
    [Environment]::SetEnvironmentVariable('SENTRI_INSTALL_REFRESH', $null, 'User')
}

function Test-InPath([string]$list, [string]$dir) {
    $want = $dir.TrimEnd('\')
    foreach ($entry in ($list -split ';')) {
        if (-not $entry) { continue }
        $expanded = [Environment]::ExpandEnvironmentVariables($entry).TrimEnd('\')
        if ($expanded -ieq $want) { return $true }
    }
    return $false
}

function Confirm-Choice([string]$question) {
    if (-not $script:InputInteractive) { return $false }
    $answer = Read-Host "  $question [Y/n]"
    return ($answer -eq '' -or $answer -match '^(y|yes|s|si)$')
}

# Puts `dir` on the user PATH with consent. Returns $true when it changed it.
function Set-PathEntry([string]$dir) {
    if (-not $script:OnWindows) {
        Row warn 'PATH' 'not Windows: PATH left unchanged'
        return $false
    }
    $userPath = Get-UserPath
    if (Test-InPath $userPath $dir) {
        Row ok 'PATH' "$(Tilde $dir) is already on the user PATH; nothing to change"
        return $false
    }
    if ($NoModifyPath) {
        Row warn 'PATH' "$(Tilde $dir) is not on PATH (-NoModifyPath: not changing it)"
        Note 'Add it yourself: Settings > System > About > Advanced system settings >'
        Note "Environment Variables > Path (user) > New > $dir"
        return $false
    }
    $consent = $AddToPath
    if (-not $consent) {
        $consent = Confirm-Choice "Add $(Tilde $dir) to your user PATH?"
    }
    if (-not $consent) {
        Row warn 'PATH' "$(Tilde $dir) is not on PATH (not changed without your consent)"
        Note "Run the installer again with -AddToPath, or add $dir to your user PATH."
        return $false
    }
    $new = if ($userPath) { $userPath.TrimEnd(';') + ';' + $dir } else { $dir }
    try {
        Set-UserPath $new
    } catch {
        Row fail 'PATH' "cannot change the user PATH: $($_.Exception.Message)"
        Note "Add $dir to your user PATH yourself."
        return $false
    }
    Row ok 'PATH' "added $(Tilde $dir) to the user PATH"
    return $true
}

function Remove-PathEntry([string]$dir) {
    if (-not $script:OnWindows) { return }
    $userPath = Get-UserPath
    if (-not (Test-InPath $userPath $dir)) { Row info 'PATH' 'no entry added by this installer'; return }
    $want = $dir.TrimEnd('\')
    $kept = @($userPath -split ';' | Where-Object {
            $_ -and ([Environment]::ExpandEnvironmentVariables($_).TrimEnd('\') -ine $want) })
    Set-UserPath ($kept -join ';')
    Row ok 'PATH' "removed $(Tilde $dir) from the user PATH"
}

# ------------------------------------------------------------ downloads

function Get-ReleasesUrl {
    if ($env:SENTRI_INSTALL_RELEASES_URL) { return $env:SENTRI_INSTALL_RELEASES_URL.TrimEnd('/') }
    return "https://github.com/$SentriRepo/releases"
}

function Get-ReleaseUrl([string]$file) {
    $base = Get-ReleasesUrl
    if ($Tag) { return "$base/download/$Tag/$file" }
    return "$base/latest/download/$file"
}

function Format-Bytes([long]$n) {
    if ($n -ge 1MB) { return '{0:N1} MB' -f ($n / 1MB) }
    if ($n -ge 1KB) { return '{0:N1} KB' -f ($n / 1KB) }
    return "$n B"
}

# Downloads `url` to `out`, showing real progress. $false when the server
# answers 404 (nothing published); other failures throw.
function Get-Remote([string]$url, [string]$out, [switch]$Progress) {
    if ($url -match '^file://') {
        $local = ([Uri]$url).LocalPath
        if (-not (Test-Path -LiteralPath $local -PathType Leaf)) { return $false }
        Copy-Item -LiteralPath $local -Destination $out -Force
        return $true
    }
    $request = [System.Net.HttpWebRequest]::Create($url)
    $request.UserAgent = 'sentri-installer'
    $request.Timeout = 30000
    $request.ReadWriteTimeout = 30000
    try {
        $response = $request.GetResponse()
    } catch [System.Net.WebException] {
        $r = $_.Exception.Response
        if ($r -and [int]$r.StatusCode -eq 404) { return $false }
        throw
    }
    $total = $response.ContentLength
    $in = $response.GetResponseStream()
    $file = [IO.File]::Create($out)
    try {
        $buffer = New-Object byte[] 65536
        $done = 0L
        $shown = [Diagnostics.Stopwatch]::StartNew()
        while (($read = $in.Read($buffer, 0, $buffer.Length)) -gt 0) {
            $file.Write($buffer, 0, $read)
            $done += $read
            if ($Progress -and -not $Quiet -and $script:Interactive -and $shown.ElapsedMilliseconds -ge 200) {
                $shown.Restart()
                $of = ''
                if ($total -gt 0) { $of = ' of {0} ({1}%)' -f (Format-Bytes $total), [int](100 * $done / $total) }
                [Console]::Out.Write("`r     $C_GRAY$(Format-Bytes $done)$of$C_RESET$ESC[K")
            }
        }
        if ($Progress -and -not $Quiet -and $script:Interactive) { [Console]::Out.Write("`r$ESC[K") }
    } finally {
        $file.Dispose(); $in.Dispose(); $response.Dispose()
    }
    return $true
}

# Downloads, verifies and unpacks the published build. Returns the path of
# sentri.exe, or $null when no build is published.
function Get-Release([string]$work) {
    $archive = "sentri-$Target.zip"
    $label = if ($Tag) { $Tag } else { 'latest' }
    Row info 'release' "$label for $Target"
    if ($env:SENTRI_INSTALL_RELEASES_URL) {
        Row warn 'source' "$(Get-ReleasesUrl), not the official releases (SENTRI_INSTALL_RELEASES_URL)"
    }
    $sums = Join-Path $work 'SHA256SUMS'
    try {
        if (-not (Get-Remote (Get-ReleaseUrl 'SHA256SUMS') $sums)) { return $null }
    } catch {
        Fail $E_DOWNLOAD "Could not reach $(Get-ReleasesUrl)" $_.Exception.Message 'Check your connection (or proxy) and retry.'
    }
    $zip = Join-Path $work $archive
    try {
        $ok = Get-Remote (Get-ReleaseUrl $archive) $zip -Progress
    } catch {
        $ok = $false
    }
    if (-not $ok) {
        Fail $E_DOWNLOAD "Could not download $archive ($label)" 'The release lists checksums but the archive failed to download; retry later.'
    }
    Row ok 'download' "$archive ($(Format-Bytes (Get-Item -LiteralPath $zip).Length))"
    $expected = $null
    foreach ($line in Get-Content -LiteralPath $sums) {
        $parts = $line.Trim() -split '\s+', 2
        if ($parts.Count -eq 2 -and $parts[1].TrimStart('*') -eq $archive) { $expected = $parts[0].ToLowerInvariant(); break }
    }
    if (-not $expected) {
        Fail $E_CHECKSUM "SHA256SUMS of $label has no entry for $archive" 'Refusing to install a file that cannot be verified.'
    }
    $actual = (Get-FileHash -LiteralPath $zip -Algorithm SHA256).Hash.ToLowerInvariant()
    if ($expected -ne $actual) {
        Fail $E_CHECKSUM "Checksum mismatch for $archive" "expected $expected" "got      $actual" 'The download is corrupt or was altered; nothing was installed.'
    }
    Row ok 'checksum' 'SHA-256 matches'
    $unpacked = Join-Path $work 'unpacked'
    try {
        Expand-Archive -LiteralPath $zip -DestinationPath $unpacked -Force
    } catch {
        Fail $E_DOWNLOAD "Cannot unpack $archive" 'The archive is damaged; retry the installation.'
    }
    $exe = Get-ChildItem -LiteralPath $unpacked -Recurse -Filter 'sentri.exe' | Select-Object -First 1
    if (-not $exe) { Fail $E_DOWNLOAD "$archive does not contain sentri.exe" }
    $script:InstallSource = $label
    return $exe.FullName
}

# ------------------------------------------------------------ source builds

function Get-Checkout {
    if ($SourceDir) { return (Resolve-Path -LiteralPath $SourceDir).Path }
    if ($PSScriptRoot -and (Test-Path -LiteralPath (Join-Path $PSScriptRoot 'crates\sentri-cli\Cargo.toml'))) {
        return $PSScriptRoot
    }
    return $null
}

function Get-RustVersion {
    $cargo = Get-Command cargo -ErrorAction SilentlyContinue
    if (-not $cargo) { return $null }
    $text = & cargo --version 2>$null
    if ($text -match '^cargo (\d+)\.(\d+)') { return @([int]$Matches[1], [int]$Matches[2]) }
    return $null
}

function Build-FromSource([string]$work) {
    $rust = Get-RustVersion
    if (-not $rust) {
        Fail $E_BUILD 'Building from source needs Rust, which is not installed' 'Install it from https://rustup.rs (winget install Rustlang.Rustup), then run this installer again.'
    }
    if ($rust[0] -eq 1 -and $rust[1] -lt $MinRustMinor) {
        Fail $E_BUILD "Rust 1.$($rust[1]) is too old; SENTRI needs 1.$MinRustMinor or newer" 'Update it: rustup update stable'
    }
    $dir = Get-Checkout
    if ($dir) {
        $script:InstallSource = $dir
    } else {
        if (-not (Get-Command git -ErrorAction SilentlyContinue)) {
            Fail $E_BUILD 'Cloning the source needs git' 'Install it: winget install Git.Git'
        }
        $dir = Join-Path $work 'src'
        $cloneArgs = @('clone', '-q', '--depth', '1')
        if ($Tag) { $cloneArgs += @('--branch', $Tag) }
        $cloneArgs += @("https://github.com/$SentriRepo.git", $dir)
        Row info 'clone' "https://github.com/$SentriRepo $Tag"
        & git @cloneArgs | Out-Host
        if ($LASTEXITCODE -ne 0) { Fail $E_DOWNLOAD 'git clone failed' 'Check your connection and that the tag exists.' }
        $script:InstallSource = "https://github.com/$SentriRepo.git"
    }
    # Before building: the checkout may move on meanwhile.
    if (Get-Command git -ErrorAction SilentlyContinue) {
        $head = & {
            $ErrorActionPreference = 'Continue' # not a repository: no commit, no error
            & git -C $dir rev-parse HEAD 2>$null
        }
        if ($LASTEXITCODE -eq 0) { $script:InstallCommit = $head }
    }
    Row info 'build' "cargo build --release --locked in $(Tilde $dir)"
    Note "Cargo's own output follows; the first build takes a few minutes."
    Push-Location -LiteralPath $dir
    try {
        $buildArgs = @('build', '--release', '--locked', '-p', 'sentri-cli')
        if ($Quiet) { $buildArgs += '--quiet' }
        & cargo @buildArgs | Out-Host
        if ($LASTEXITCODE -ne 0) {
            Fail $E_BUILD 'cargo build failed' "Read the first 'error' line above." 'The MSVC linker comes with Visual Studio Build Tools (C++ workload).' "Report it at https://github.com/$SentriRepo/issues"
        }
    } finally {
        Pop-Location
    }
    $targetDir = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $dir 'target' }
    $exe = Join-Path $targetDir 'release\sentri.exe'
    if (-not (Test-Path -LiteralPath $exe)) { Fail $E_BUILD "cargo finished but $exe is missing" }
    Row ok 'build' "compiled $(Tilde $exe)"
    return $exe
}

# ------------------------------------------------------------ install

function Get-VersionLine([string]$exe) {
    $ErrorActionPreference = 'Continue'
    try {
        $out = & $exe --version 2>$null | Select-Object -First 1
        return [string]$out
    } catch {
        return ''
    }
}

function Test-Runs([string]$exe) {
    $ErrorActionPreference = 'Continue'
    try {
        $null = & $exe --help 2>$null
        return ($LASTEXITCODE -eq 0)
    } catch {
        return $false
    }
}

function Invoke-Install {
    $script:InstallSource = ''
    $script:InstallCommit = ''
    Stage 'System check'
    $arch = $env:PROCESSOR_ARCHITECTURE
    if ($env:PROCESSOR_ARCHITEW6432) { $arch = $env:PROCESSOR_ARCHITEW6432 }
    switch ($arch) {
        'AMD64' { Row ok 'system' "Windows x86_64 (PowerShell $($PSVersionTable.PSVersion))" }
        'ARM64' {
            Row warn 'system' 'Windows on ARM: installing the x86_64 build, which runs under emulation'
        }
        default {
            if ($script:OnWindows) {
                Fail $E_UNSUPPORTED "No build for Windows on $arch" 'SENTRI is published for x86_64 (and runs emulated on ARM64).'
            }
            Row warn 'system' "not Windows ($arch): test mode"
        }
    }
    $rust = Get-RustVersion
    if ($rust) { Row ok 'rust' "1.$($rust[1]) (only needed to build from source)" }
    else { Row info 'rust' 'not installed (only needed to build from source)' }

    $receipt = Read-Receipt
    if ($Update -and -not $receipt['method']) {
        Fail $E_USAGE '-Update found no previous installation made by this installer' 'Run the installer without -Update to install SENTRI.'
    }
    $dir = $InstallDir
    if (-not $dir -and $receipt['bin']) { $dir = Split-Path -Parent $receipt['bin'] }
    if (-not $dir) { $dir = Get-DefaultInstallDir }
    $dir = [IO.Path]::GetFullPath($dir)

    $how = $Method
    if ($Update -and -not $MethodGiven -and $receipt['method']) { $how = $receipt['method'] }
    if ($how -eq 'auto' -and (Get-Checkout) -and $rust) { $how = 'source' }

    Stage 'Installation'
    $work = Join-Path ([IO.Path]::GetTempPath()) ("sentri-install-" + [Guid]::NewGuid().ToString('N').Substring(0, 8))
    New-Item -ItemType Directory -Path $work | Out-Null
    $script:WorkDir = $work
    $built = $null
    if ($how -ne 'source') {
        $built = Get-Release $work
        if (-not $built) {
            if ($how -eq 'release') {
                Fail $E_DOWNLOAD "No published build found ($(if ($Tag) { $Tag } else { 'latest' })) at $(Get-ReleasesUrl)" 'Check the tag or your connection, or build from source: -Method source'
            }
            if (-not $rust) {
                Fail $E_DOWNLOAD 'No published build yet, and Rust is not installed to build one' 'Install Rust from https://rustup.rs, then run this installer again.'
            }
            Row info 'release' 'none published; building from source instead'
            $how = 'source'
        } else {
            $how = 'release'
        }
    }
    if ($how -eq 'source') { $built = Build-FromSource $work }

    # Stage next to the destination, check it runs, then swap it in: a
    # failure never leaves a broken or missing sentri.exe behind. A running
    # sentri.exe cannot be overwritten on Windows, but it can be renamed.
    try {
        New-Item -ItemType Directory -Force -Path $dir | Out-Null
    } catch {
        Fail $E_FAIL "Cannot create $(Tilde $dir)" 'Choose another directory: -InstallDir <dir>'
    }
    $dest = Join-Path $dir 'sentri.exe'
    $previous = ''
    if (Test-Path -LiteralPath $dest) { $previous = Get-VersionLine $dest }
    $staged = Join-Path $dir '.sentri.new.exe'
    $script:StagedBin = $staged
    Copy-Item -LiteralPath $built -Destination $staged -Force
    if (-not $script:OnWindows) { & chmod 755 $staged } # test mode on Linux
    $versionLine = Get-VersionLine $staged
    if ($versionLine -notlike 'sentri *') {
        Fail $E_VERIFY 'The new binary does not run on this system' "It printed: $versionLine" 'Try building from source: -Method source'
    }
    $old = Join-Path $dir 'sentri.old.exe'
    Remove-Item -LiteralPath $old -Force -ErrorAction SilentlyContinue
    if (Test-Path -LiteralPath $dest) { Move-Item -LiteralPath $dest -Destination $old -Force }
    Move-Item -LiteralPath $staged -Destination $dest -Force
    $script:StagedBin = $null
    $script:InstalledBin = $dest
    Remove-Item -LiteralPath $old -Force -ErrorAction SilentlyContinue # in use: removed next time
    $version = $versionLine.Substring(7)
    if ($previous -and $previous -ne $versionLine) {
        Row ok 'installed' "$(Tilde $dest) ($previous $S_ARROW $version)"
    } elseif ($previous) {
        Row ok 'installed' "$(Tilde $dest) (reinstalled $version)"
    } else {
        Row ok 'installed' (Tilde $dest)
    }

    Stage 'PATH setup'
    $added = Set-PathEntry $dir
    if ($receipt['path_user'] -eq '1') { $added = $true } # still ours to remove later
    $onPath = Test-InPath $env:Path $dir
    if (-not $onPath -and (Test-InPath (Get-UserPath) $dir)) {
        $env:Path = $env:Path.TrimEnd(';') + ';' + $dir # this session too
        $onPath = $true
    }

    Stage 'Verification'
    $check = Get-VersionLine $dest
    if ($check -like 'sentri *') { Row ok 'version' $check }
    else { Fail $E_VERIFY "$(Tilde $dest) does not run" "It printed: $check" }
    if (Test-Runs $dest) { Row ok 'runs' 'sentri --help answers' }
    else { Fail $E_VERIFY 'sentri --help failed' "Run $dest --help to see the error." }
    $found = Get-Command sentri -CommandType Application -ErrorAction SilentlyContinue | Select-Object -First 1
    if ($found -and $found.Source -ne $dest) {
        Row warn 'shadowed' "'sentri' runs $(Tilde $found.Source) first, not the new one"
        Note 'Remove it (cargo: cargo uninstall sentri-cli) or put the new directory earlier in PATH.'
    }
    try {
        Write-Receipt $how $version $dest $script:InstallSource $added
    } catch {
        Row warn 'record' "could not write $(Get-ReceiptFile); sentri doctor will know less"
    }

    Stage 'First launch'
    $cfg = Join-Path (Get-ConfigDir) 'config\config.toml'
    $db = Join-Path (Get-DataDir) 'sentri.db'
    if (Test-Path -LiteralPath $cfg) { Row ok 'config' "existing configuration kept: $(Tilde $cfg)" }
    else { Row info 'config' 'none yet; the first run opens the setup wizard' }
    if (Test-Path -LiteralPath $db) { Row ok 'data' "existing database kept: $(Tilde $db) ($(Format-Bytes (Get-Item -LiteralPath $db).Length))" }

    if ($Quiet) {
        Out-Line "sentri $version installed at $dest"
        return
    }
    Blank
    Out-Line ("  {0}{1} SENTRI {2} is ready.{3}" -f ($C_GREEN + $C_BOLD), $S_OK, $version, $C_RESET)
    Blank
    if ($onPath) {
        Say '  Start SENTRI (new terminals find it too):'
    } else {
        Say '  sentri.exe is not on PATH; start it with its full path:'
        Out-Line ("     {0}& '{1}'{2}" -f $C_AQUA, $dest, $C_RESET)
        Blank
        Say '  Or, once it is on PATH:'
    }
    Blank
    Out-Line ("     {0}sentri{1}              {2}open the radar; the first run walks you through setup{1}" -f ($C_AQUA + $C_BOLD), $C_RESET, $C_GRAY)
    Out-Line ("     {0}sentri doctor{1}       {2}check this installation{1}" -f $C_AQUA, $C_RESET, $C_GRAY)
    Out-Line ("     {0}sentri update{1}       {2}update it later, keeping your data{1}" -f $C_AQUA, $C_RESET, $C_GRAY)
    Blank
}

# ----------------------------------------------------------- uninstall

function Remove-Dir([bool]$purge, [string]$label, [string]$dir) {
    if (-not (Test-Path -LiteralPath $dir)) { return }
    if ($purge) {
        try {
            Remove-Item -LiteralPath $dir -Recurse -Force
            Row ok $label "deleted $(Tilde $dir)"
        } catch {
            Row fail $label "cannot delete $(Tilde $dir): $($_.Exception.Message)"
        }
    } else {
        Row info $label "kept $(Tilde $dir)"
    }
}

function Get-DirSize([string]$dir) {
    $bytes = (Get-ChildItem -LiteralPath $dir -Recurse -Force -File -ErrorAction SilentlyContinue |
        Measure-Object -Property Length -Sum).Sum
    if (-not $bytes) { return '0 KB' }
    if ($bytes -ge 1MB) { return ('{0:N1} MB' -f ($bytes / 1MB)) }
    return ('{0:N0} KB' -f [math]::Ceiling($bytes / 1KB))
}

# Deleting personal data needs an explicit yes: asked at the console, or
# -Yes. Returns $false when the person says no: then nothing is removed.
function Confirm-Purge {
    $doomed = @()
    if ($PurgeConfig -or $Purge) { $doomed += Get-ConfigDir }
    if ($PurgeData -or $Purge) { $doomed += Get-DataDir }
    if ($PurgeCache -or $Purge) { $doomed += Get-CacheDir }
    if ($doomed.Count -eq 0) { return $true }
    $doomed = @($doomed | Where-Object { Test-Path -LiteralPath $_ })
    if ($doomed.Count -eq 0) {
        Row info 'purge' 'nothing to delete: no configuration, data or cache found'
        return $true
    }
    Row warn 'purge' 'this deletes, for good:'
    foreach ($d in $doomed) { Note "  $(Tilde $d) ($(Get-DirSize $d))" }
    Note 'Your saved opportunities, calendar entries and settings live there.'
    if ($Yes) { return $true }
    if (-not $script:InputInteractive) {
        Fail $E_USAGE 'Not deleting personal data without confirmation' 'Run it in a console to be asked, or add -Yes to confirm.'
    }
    $answer = Read-Host "  Delete these permanently? [y/N]"
    return ($answer -match '^(y|yes|s|si)$')
}

function Invoke-Uninstall {
    $script:Stages = 2
    Stage 'Find the installation'
    $receipt = Read-Receipt
    $bin = $receipt['bin']
    if (-not $bin) {
        $d = if ($InstallDir) { $InstallDir } else { Get-DefaultInstallDir }
        $bin = Join-Path $d 'sentri.exe'
    }
    if ($receipt['method']) { Row ok 'found' "$(Tilde $bin) (installed from $($receipt['method']))" }
    elseif (Test-Path -LiteralPath $bin) { Row info 'found' "$(Tilde $bin) (no install record)" }
    else { Row info 'binary' "not at $(Tilde $bin)" }

    if (-not (Confirm-Purge)) {
        Blank
        Out-Line ("  {0}{1} Cancelled.{2} Nothing was removed." -f $C_YELLOW, $S_WARN, $C_RESET)
        return
    }

    Stage 'Remove'
    $dir = Split-Path -Parent $bin
    if (Test-Path -LiteralPath $bin) {
        if ((Get-VersionLine $bin) -like 'sentri *') {
            # A program that just ran, or that an antivirus is still scanning,
            # keeps its file locked for a moment: retry for a few seconds
            # before blaming a running SENTRI.
            $removed = $false
            for ($try = 1; $try -le 20 -and -not $removed; $try++) {
                try {
                    Remove-Item -LiteralPath $bin -Force -ErrorAction Stop
                    $removed = $true
                } catch {
                    Start-Sleep -Milliseconds 250
                }
            }
            if (-not $removed) {
                Fail $E_FAIL "Cannot remove $(Tilde $bin)" 'Close every running SENTRI (it may be in use) and retry.'
            }
            Row ok 'binary' "removed $(Tilde $bin)"
        } else {
            Row warn 'binary' "$(Tilde $bin) does not look like SENTRI; left in place"
        }
    }
    Remove-Item -LiteralPath (Join-Path $dir 'sentri.old.exe') -Force -ErrorAction SilentlyContinue
    if ((Test-Path -LiteralPath $dir) -and -not (Get-ChildItem -LiteralPath $dir -Force)) {
        Remove-Item -LiteralPath $dir -Force -ErrorAction SilentlyContinue
    }
    if ($receipt['path_user'] -eq '1') {
        Remove-PathEntry $dir
    } else {
        Row info 'PATH' 'no entry added by this installer'
    }
    Remove-Item -LiteralPath (Get-ReceiptFile) -Force -ErrorAction SilentlyContinue

    Remove-Dir ($PurgeConfig -or $Purge) 'config' (Get-ConfigDir)
    Remove-Dir ($PurgeData -or $Purge) 'data' (Get-DataDir)
    Remove-Dir ($PurgeCache -or $Purge) 'cache' (Get-CacheDir)
    $parent = Join-Path $env:LOCALAPPDATA 'sentri'
    if ((Test-Path -LiteralPath $parent) -and -not (Get-ChildItem -LiteralPath $parent -Force)) {
        Remove-Item -LiteralPath $parent -Force -ErrorAction SilentlyContinue
    }
    if (-not ($PurgeConfig -or $PurgeData -or $PurgeCache -or $Purge)) {
        Note 'Your configuration and data are kept. To delete them too: install.ps1 -Uninstall -Purge'
    }
    Note 'Credentials stay in Windows Credential Manager (entries named sentri:*).'
    Blank
    Out-Line ("  {0}{1} SENTRI was uninstalled.{2}" -f $C_GREEN, $S_OK, $C_RESET)
}

# ---------------------------------------------------------------- main

function Invoke-Main {
    if ($Help) { Show-Usage; return 0 }
    if (($PurgeConfig -or $PurgeData -or $PurgeCache -or $Purge) -and -not $Uninstall) {
        [Console]::Error.WriteLine('install.ps1: -Purge* only works together with -Uninstall')
        return $E_USAGE
    }
    if ($Tag -and $Tag -notmatch '^v') { $script:Tag = "v$Tag" }
    $ErrorActionPreference = 'Stop'
    if (-not $script:OnWindows -and -not $env:SENTRI_INSTALL_TEST) {
        [Console]::Error.WriteLine('install.ps1 is for Windows. On Linux, macOS and Termux use install.sh:')
        [Console]::Error.WriteLine("  curl -fsSL https://raw.githubusercontent.com/$SentriRepo/main/install.sh | sh")
        return $E_UNSUPPORTED
    }
    if (-not $env:LOCALAPPDATA -or -not $env:APPDATA) {
        [Console]::Error.WriteLine('install.ps1: LOCALAPPDATA and APPDATA must be set')
        return $E_FAIL
    }
    # Windows PowerShell 5.1 may default to TLS 1.0, which GitHub refuses.
    try {
        [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12
    } catch { }

    $script:WorkDir = $null
    $script:StagedBin = $null
    $script:InstalledBin = $null
    $finished = $false
    try {
        # Anything a command leaves on the pipeline is shown, never mixed
        # into the exit code.
        if ($Uninstall) {
            Invoke-Uninstall | Out-Host
        } else {
            Stage 'Welcome'
            Show-Welcome | Out-Host
            Invoke-Install | Out-Host
        }
        $finished = $true
        return 0
    } catch [SentriFailure] {
        $e = $_.Exception
        [Console]::Error.WriteLine('')
        [Console]::Error.WriteLine(("  {0}{1} {2}{3}" -f ($C_RED + $C_BOLD), $S_FAIL, $e.Message, $C_RESET))
        foreach ($fix in $e.Fixes) {
            [Console]::Error.WriteLine(("    {0}{1}{2} {3}" -f $C_YELLOW, $S_ARROW, $C_RESET, $fix))
        }
        [Console]::Error.WriteLine('')
        if ($script:InstalledBin) {
            [Console]::Error.WriteLine("  ${C_GRAY}The binary is installed at $(Tilde $script:InstalledBin), but the step above failed.$C_RESET")
        } else {
            [Console]::Error.WriteLine("  ${C_GRAY}SENTRI was not installed or changed.$C_RESET")
        }
        [Console]::Error.WriteLine("  ${C_GRAY}Help: docs/installation.md#troubleshooting$C_RESET")
        $finished = $true
        return $e.Code
    } catch {
        [Console]::Error.WriteLine('')
        [Console]::Error.WriteLine(("  {0}{1} {2}{3}" -f ($C_RED + $C_BOLD), $S_FAIL, $_.Exception.Message, $C_RESET))
        [Console]::Error.WriteLine("  ${C_GRAY}Help: docs/installation.md#troubleshooting$C_RESET")
        $finished = $true
        return $E_FAIL
    } finally {
        # Also runs on Ctrl+C: never leave a half-copied binary or temp files.
        if ($script:StagedBin) { Remove-Item -LiteralPath $script:StagedBin -Force -ErrorAction SilentlyContinue }
        if ($script:WorkDir) { Remove-Item -LiteralPath $script:WorkDir -Recurse -Force -ErrorAction SilentlyContinue }
        if ($script:UseColor) { [Console]::Out.Write("$ESC[?25h$C_RESET") }
        if (-not $finished) {
            if ($script:InstalledBin) {
                [Console]::Error.WriteLine("`n  $S_WARN Interrupted. The binary is installed; run the installer again to finish setup.")
            } else {
                [Console]::Error.WriteLine("`n  $S_WARN Interrupted. Nothing was installed or changed.")
            }
        }
    }
}

$code = Invoke-Main
# Run as a file: report the result as the exit code. Through `irm | iex`
# (no script path) an `exit` would close the user's PowerShell window.
if ($PSCommandPath -or $MyInvocation.MyCommand.Path) {
    exit $code
}
$global:LASTEXITCODE = $code
