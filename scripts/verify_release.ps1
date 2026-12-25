param(
    [string]$Tag = "v2.0.5",
    [string]$Repo = "MysticEnvixity/mukyu-launcher",
    [string]$Token = "",
    [string]$AssetsDir = "",
    [string]$StageX64 = "",
    [string]$StageArm64 = "",
    [string]$StageX86 = "",
    [string]$InnoExtract = "",
    [switch]$SkipInstall
)
$ErrorActionPreference = "Stop"
try { [Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12 } catch { }
$root = Resolve-Path (Join-Path $PSScriptRoot "..")
if (-not $Tag.StartsWith("v")) { throw "Tag must start with v, for example v2.0.5" }
$version = $Tag.Substring(1)
if (-not $Token) { $Token = $env:GH_TOKEN }
if (-not $Token) { $Token = $env:GITHUB_TOKEN }

$headers = @{
    "Accept" = "application/vnd.github+json"
    "X-GitHub-Api-Version" = "2022-11-28"
    "User-Agent" = "mukyu-release-verify"
}
if ($Token) { $headers["Authorization"] = "Bearer $Token" }

function Assert-True($Condition, [string]$Message) {
    if (-not $Condition) { throw $Message }
}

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

function Get-Sha256([string]$Path) {
    return (Get-FileHash -Path $Path -Algorithm SHA256).Hash.ToLowerInvariant()
}

function Read-TextNoCr([string]$Path) {
    $bytes = [System.IO.File]::ReadAllBytes($Path)
    foreach ($b in $bytes) { if ($b -eq 13) { throw "File contains CR bytes: $Path" } }
    return [System.Text.Encoding]::UTF8.GetString($bytes)
}

function Read-RepoText([string]$Path) {
    $text = [System.Text.Encoding]::UTF8.GetString([System.IO.File]::ReadAllBytes($Path))
    return $text.Replace("`r`n", "`n").Replace("`r", "`n")
}

function Compare-Tree([string]$ExpectedDir, [string]$ActualDir) {
    $expected = (Resolve-Path $ExpectedDir).Path
    $actual = (Resolve-Path $ActualDir).Path
    $count = 0
    foreach ($file in Get-ChildItem -Path $expected -Recurse -File) {
        $rel = $file.FullName.Substring($expected.Length).TrimStart('\')
        if ($rel -eq "README.txt" -or $rel -eq "DISCLOSURE.md") { continue }
        $target = Join-Path $actual $rel
        Assert-True (Test-Path $target) "Missing installed file: $rel"
        $a = Get-Sha256 $file.FullName
        $b = Get-Sha256 $target
        Assert-True ($a -eq $b) "Hash mismatch for ${rel}: expected $a, got $b"
        $count++
    }
    Write-Host "PASS file tree matches stage ($count files): $ActualDir"
}

$tmp = Join-Path ([System.IO.Path]::GetTempPath()) ("mukyu-verify-" + [guid]::NewGuid().ToString("N"))
New-Item -ItemType Directory -Force $tmp | Out-Null
$assets = $AssetsDir
$downloadedAssets = $false
try {
    $expectedNames = @("Mukyu_Launcher_Setup.exe", "Mukyu_Launcher_Setup_arm64.exe", "Mukyu_Launcher_Setup_x86.exe")
    if (-not $assets) {
        $assets = Join-Path $tmp "assets"
        New-Item -ItemType Directory -Force $assets | Out-Null
        $uri = "https://api.github.com/repos/$Repo/releases/tags/$Tag"
        $release = Invoke-RestMethod -Uri $uri -Headers $headers -Method Get
        $names = @($release.assets | ForEach-Object { $_.name })
        foreach ($name in $names) {
            Assert-True ($name -notlike "*.zip") "Release $Tag must not have zip assets (found $name)"
        }
        foreach ($name in $expectedNames) {
            $asset = $release.assets | Where-Object { $_.name -eq $name } | Select-Object -First 1
            Assert-True ($null -ne $asset) "Release $Tag is missing asset $name"
            $dest = Join-Path $assets $name
            $url = if ($asset.browser_download_url) { $asset.browser_download_url } else { $asset.url }
            $curlArgs = @("-fsSL", "--retry", "3", "-o", $dest)
            if ($Token) { $curlArgs += @("-H", "Authorization: Bearer $Token") }
            if (-not $asset.browser_download_url) { $curlArgs += @("-H", "Accept: application/octet-stream") }
            $curlArgs += $url
            & curl.exe @curlArgs
            Assert-True ($LASTEXITCODE -eq 0) "Could not download $name"
            if ($asset.digest -and $asset.digest.StartsWith("sha256:")) {
                $want = $asset.digest.Substring(7).ToLowerInvariant()
                $got = Get-Sha256 $dest
                Assert-True ($got -eq $want) "SHA-256 mismatch for ${name}: release says $want, file is $got"
            }
        }
        Assert-True ($names.Count -eq 3) "Release $Tag must have exactly 3 Setup assets, found $($names.Count): $($names -join ', ')"
        $downloadedAssets = $true
    } else {
        Assert-True (Test-Path $assets) "Assets folder not found: $assets"
        $assets = (Resolve-Path $assets).Path
        $names = @(Get-ChildItem -Path $assets -File | ForEach-Object { $_.Name })
        foreach ($name in $names) {
            Assert-True ($name -notlike "*.zip") "Assets folder must not have zip files (found $name)"
        }
        foreach ($name in $expectedNames) {
            Assert-True (Test-Path (Join-Path $assets $name)) "Missing asset: $name"
        }
        Assert-True ($names.Count -eq 3) "Assets folder must have exactly 3 Setup files, found $($names.Count): $($names -join ', ')"
    }
    Write-Host "PASS asset set: 3 Setup files for $Tag"

    $inno = $InnoExtract
    if (-not $inno) {
        $inno = Join-Path $tmp "innoextract.exe"
        curl.exe -fsSL --retry 3 -o $inno "https://github.com/crazy-max/innoextract/releases/download/v1.13.0/innoextract-windows-amd64.exe"
        Assert-True ($LASTEXITCODE -eq 0) "Could not download innoextract 1.13"
    } else {
        $inno = (Resolve-Path $inno).Path
    }
    $innoVersion = (& $inno --version 2>&1 | Out-String)
    Assert-True ($innoVersion -match "1\.13") "innoextract 1.13 is required; found: $innoVersion"

    $machines = @{ x64 = 0x8664; x86 = 0x014c; arm64 = 0xaa64 }
    $entries = @(
        @{ Arch = "x64"; Name = "Mukyu_Launcher_Setup.exe"; Readme = "x64\README.txt"; Stage = $StageX64 },
        @{ Arch = "arm64"; Name = "Mukyu_Launcher_Setup_arm64.exe"; Readme = "packaging\windows\README-arm64.txt"; Stage = $StageArm64 },
        @{ Arch = "x86"; Name = "Mukyu_Launcher_Setup_x86.exe"; Readme = "x86\README.txt"; Stage = $StageX86 }
    )
    $extracted = @{}
    foreach ($entry in $entries) {
        $setup = Join-Path $assets $entry.Name
        $out = Join-Path $tmp ("extract-" + $entry.Arch)
        New-Item -ItemType Directory -Force $out | Out-Null
        & $inno -s -d $out $setup 2>&1 | Out-Null
        Assert-True ($LASTEXITCODE -eq 0) "innoextract failed for $($entry.Name)"
        $app = Join-Path $out "app"
        if (-not (Test-Path (Join-Path $app "MukyuLauncher.exe"))) {
            $found = Get-ChildItem -Path $out -Recurse -File -Filter "MukyuLauncher.exe" | Select-Object -First 1
            Assert-True ($null -ne $found) "MukyuLauncher.exe is missing inside $($entry.Name)"
            $app = $found.DirectoryName
        }
        $extracted[$entry.Arch] = $app
        $exe = Join-Path $app "MukyuLauncher.exe"

        $machine = [int](Get-PeMachine $exe)
        Assert-True ($machine -eq $machines[$entry.Arch]) ("{0} exe has PE machine 0x{1:x}, expected 0x{2:x}" -f $entry.Name, $machine, $machines[$entry.Arch])
        $vi = (Get-Item $exe).VersionInfo
        Assert-True ($vi.FileVersion -eq $version) "$($entry.Name) FileVersion '$($vi.FileVersion)' is not '$version'"
        Assert-True ($vi.ProductVersion -eq $version) "$($entry.Name) ProductVersion '$($vi.ProductVersion)' is not '$version'"
        $binText = [System.Text.Encoding]::UTF8.GetString([System.IO.File]::ReadAllBytes($exe)).Replace("`0", "")
        Assert-True ($binText.Contains("Microsoft.Windows.Common-Controls")) "$($entry.Name) is missing the Common Controls v6 manifest"

        $readmeInstalled = Read-TextNoCr (Join-Path $app "README.txt")
        $readmeRepo = Read-RepoText (Join-Path $root $entry.Readme)
        Assert-True ($readmeInstalled -eq $readmeRepo) "$($entry.Name) README.txt does not match $($entry.Readme)"
        $discInstalled = Read-TextNoCr (Join-Path $app "DISCLOSURE.md")
        $discRepo = Read-RepoText (Join-Path $root "DISCLOSURE.md")
        Assert-True ($discInstalled -eq $discRepo) "$($entry.Name) DISCLOSURE.md does not match repo DISCLOSURE.md"

        if ($entry.Stage) {
            Assert-True (Test-Path $entry.Stage) "Stage folder not found: $($entry.Stage)"
            Compare-Tree $entry.Stage $app
        }
        Write-Host "PASS unpack $($entry.Name): $($entry.Arch), version $version, README/DISCLOSURE match with LF"
    }

    if (-not $SkipInstall) {
        $hostArch = $env:PROCESSOR_ARCHITECTURE
        $installArchs = @()
        if ($hostArch -eq "AMD64") { $installArchs = @("x64", "x86") }
        elseif ($hostArch -eq "ARM64") { $installArchs = @("x64", "x86", "arm64") }
        elseif ($hostArch -eq "x86") { $installArchs = @("x86") }
        foreach ($arch in $installArchs) {
            $entry = $entries | Where-Object { $_.Arch -eq $arch } | Select-Object -First 1
            $setup = Join-Path $assets $entry.Name
            $dir = Join-Path $tmp ("install-" + $arch)
            $p = Start-Process -FilePath $setup -ArgumentList @("/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/NOICONS", "/DIR=$dir") -Wait -PassThru
            Assert-True ($p.ExitCode -eq 0) "Silent install failed for ${arch} (exit $($p.ExitCode))"
            Assert-True (Test-Path (Join-Path $dir "MukyuLauncher.exe")) "Installed folder has no MukyuLauncher.exe for $arch"
            Compare-Tree $extracted[$arch] $dir

            $foundUninstall = $null
            $roots = @(
                "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\*",
                "HKLM:\Software\Microsoft\Windows\CurrentVersion\Uninstall\*",
                "HKLM:\Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\*"
            )
            foreach ($reg in $roots) {
                $foundUninstall = Get-ItemProperty -Path $reg -ErrorAction SilentlyContinue | Where-Object { $_.DisplayName -eq "Mukyu Launcher version $version" } | Select-Object -First 1
                if ($foundUninstall) { break }
            }
            Assert-True ($null -ne $foundUninstall) "Uninstall entry missing after silent install ($arch)"
            Assert-True ($foundUninstall.DisplayVersion -eq $version) "Uninstall DisplayVersion '$($foundUninstall.DisplayVersion)' is not '$version'"

            $outFile = Join-Path $tmp "install-$arch-out.txt"
            $errFile = Join-Path $tmp "install-$arch-err.txt"
            $p = Start-Process -FilePath (Join-Path $dir "MukyuLauncher.exe") -ArgumentList @("--version") -Wait -PassThru -NoNewWindow -RedirectStandardOutput $outFile -RedirectStandardError $errFile
            Assert-True ($p.ExitCode -eq 0) "Installed $arch --version exited with code $($p.ExitCode)"
            $text = (Get-Content -Raw $outFile).Trim()
            Assert-True ($text -eq "Mukyu Launcher $version") "Installed $arch --version printed '$text'"
            $env:MUKYU_ROOT = $dir
            $p = Start-Process -FilePath (Join-Path $dir "MukyuLauncher.exe") -ArgumentList @("--bgm-report") -Wait -PassThru -NoNewWindow -RedirectStandardOutput $outFile -RedirectStandardError $errFile
            Assert-True ($p.ExitCode -eq 0) "Installed $arch --bgm-report exited with code $($p.ExitCode)"

            $unins = Join-Path $dir "unins000.exe"
            Assert-True (Test-Path $unins) "Missing uninstaller for $arch"
            $p = Start-Process -FilePath $unins -ArgumentList @("/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART") -Wait -PassThru
            Assert-True ($p.ExitCode -eq 0) "Silent uninstall failed for ${arch} (exit $($p.ExitCode))"
            $deadline = (Get-Date).AddSeconds(15)
            while ((Test-Path $dir) -and (Get-Date) -lt $deadline) { Start-Sleep -Milliseconds 250 }
            Assert-True (-not (Test-Path $dir)) "Installed folder still exists after uninstall ($arch)"
            $stillThere = $false
            foreach ($reg in $roots) {
                $hit = Get-ItemProperty -Path $reg -ErrorAction SilentlyContinue | Where-Object { $_.DisplayName -eq "Mukyu Launcher version $version" -and $_.InstallLocation -eq $dir }
                if ($hit) { $stillThere = $true }
            }
            Assert-True (-not $stillThere) "Uninstall registry entry still exists ($arch)"
            Write-Host "PASS silent install/uninstall ($arch): files, registry, --version, --bgm-report"
        }
    }

    Write-Host "PASS release verification: $Tag ($Repo)"
} finally {
    Remove-Item -Recurse -Force $tmp -ErrorAction SilentlyContinue
}
