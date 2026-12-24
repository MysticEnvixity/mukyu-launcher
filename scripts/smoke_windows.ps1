param(
    [string]$AppDir = "build\stage",
    [string]$Version = "",
    [ValidateSet("x64", "x86", "arm64", "")]
    [string]$Arch = ""
)
$ErrorActionPreference = "Stop"
$root = Resolve-Path (Join-Path $PSScriptRoot "..")
if (-not [System.IO.Path]::IsPathRooted($AppDir)) { $AppDir = Join-Path $root $AppDir }
if (-not (Test-Path $AppDir)) { throw "Missing staging folder: $AppDir" }
$AppDir = (Resolve-Path $AppDir).Path

if (-not $Version) {
    $m = Select-String -Path (Join-Path $root "Cargo.toml") -Pattern '^version = "(.+)"' | Select-Object -First 1
    if (-not $m) { throw "Cannot read the version from Cargo.toml" }
    $Version = $m.Matches[0].Groups[1].Value
}

$exe = Join-Path $AppDir "MukyuLauncher.exe"
if (-not (Test-Path $exe)) { throw "Missing $exe" }

function Get-PeMachine([string]$Path) {
    $fs = [System.IO.File]::OpenRead($Path)
    try {
        $br = New-Object System.IO.BinaryReader($fs)
        $fs.Position = 0x3c
        $peOffset = $br.ReadInt32()
        $fs.Position = $peOffset
        $sig = $br.ReadUInt32()
        if ($sig -ne 0x00004550) { throw "Not a PE file: $Path" }
        return $br.ReadUInt16()
    } finally {
        $fs.Dispose()
    }
}

$machines = @{ 0x8664 = "x64"; 0x014c = "x86"; 0xaa64 = "arm64" }
$machine = [int](Get-PeMachine $exe)
if (-not $machines.ContainsKey($machine)) { throw ("Unknown PE machine type 0x{0:x}" -f $machine) }
$detected = $machines[$machine]
if ($Arch -and $Arch -ne $detected) { throw "Expected $Arch but $exe is $detected" }
$Arch = $detected
Write-Host "PASS PE machine: $Arch"

$vi = (Get-Item $exe).VersionInfo
if ($vi.FileVersion -ne $Version) { throw "FileVersion '$($vi.FileVersion)' is not '$Version'" }
if ($vi.ProductVersion -ne $Version) { throw "ProductVersion '$($vi.ProductVersion)' is not '$Version'" }
Write-Host "PASS version info: $Version"

$binText = [System.Text.Encoding]::UTF8.GetString([System.IO.File]::ReadAllBytes($exe)).Replace("`0", "")
if (-not $binText.Contains("Microsoft.Windows.Common-Controls") -or -not $binText.Contains("6.0.0.0")) {
    throw "Missing the Common Controls v6 manifest in $exe"
}
Write-Host "PASS Common Controls v6 manifest"

$hostArch = $env:PROCESSOR_ARCHITECTURE
if ($Arch -eq "arm64" -and $hostArch -ne "ARM64") {
    Write-Host "SKIP run checks: the arm64 build cannot run on a $hostArch host"
    Write-Host "PASS smoke test ($Arch metadata)"
    return
}

$tmp = Join-Path ([System.IO.Path]::GetTempPath()) ("mukyu-smoke-" + [guid]::NewGuid().ToString("N"))
New-Item -ItemType Directory -Force $tmp | Out-Null
try {
    function Invoke-Capture([string[]]$Arguments) {
        $out = Join-Path $tmp "out.txt"
        $err = Join-Path $tmp "err.txt"
        Remove-Item $out, $err -ErrorAction SilentlyContinue
        $p = Start-Process -FilePath $exe -ArgumentList $Arguments -Wait -PassThru -NoNewWindow -RedirectStandardOutput $out -RedirectStandardError $err
        $text = ""
        if (Test-Path $out) { $text += Get-Content -Raw $out }
        if (Test-Path $err) { $text += Get-Content -Raw $err }
        return @{ Code = $p.ExitCode; Text = $text }
    }

    $r = Invoke-Capture @("--version")
    if ($r.Code -ne 0) { throw "--version exited with code $($r.Code)" }
    $expected = "Mukyu Launcher $Version"
    if ($r.Text.Trim() -ne $expected) { throw "--version printed '$($r.Text.Trim())', expected '$expected'" }
    Write-Host "PASS --version: $expected"

    $env:MUKYU_ROOT = $AppDir
    $r = Invoke-Capture @("--bgm-report")
    if ($r.Code -ne 0) { throw "--bgm-report exited with code $($r.Code): $($r.Text)" }
    Write-Host "PASS --bgm-report exit 0"
} finally {
    Remove-Item -Recurse -Force $tmp -ErrorAction SilentlyContinue
}

Write-Host "PASS smoke test ($Arch)"
