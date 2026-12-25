param(
    [Parameter(Mandatory = $true)]
    [string]$RunId,
    [string]$Tag = "v2.0.5",
    [string]$Repo = "MysticEnvixity/mukyu-launcher",
    [string]$Token = "",
    [string]$ReleaseBodyFile = "",
    [switch]$SkipPush,
    [switch]$SkipVerify
)
$ErrorActionPreference = "Stop"
try { [Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12 } catch { }
$root = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
if (-not $Tag.StartsWith("v")) { throw "Tag must start with v, for example v2.0.5" }
$version = $Tag.Substring(1)
if (-not $Token) { $Token = $env:GH_TOKEN }
if (-not $Token) { $Token = $env:GITHUB_TOKEN }
if (-not $Token) { throw "Set GH_TOKEN or GITHUB_TOKEN first." }
if ($RunId -notmatch '^[1-9][0-9]*$') { throw "RunId must be a build run number." }

$headers = @{
    "Authorization" = "Bearer $Token"
    "Accept" = "application/vnd.github+json"
    "X-GitHub-Api-Version" = "2022-11-28"
    "User-Agent" = "mukyu-release-refresh"
}

function Assert-True($Condition, [string]$Message) {
    if (-not $Condition) { throw $Message }
}

function Find-File([string]$Dir, [string]$Name) {
    $hit = Get-ChildItem -Path $Dir -Recurse -File -Filter $Name | Select-Object -First 1
    return $hit
}

$dirty = git -C $root status --porcelain
if ($dirty) { throw "Commit or stash your changes before running this script:`n$dirty" }

$tmp = Join-Path ([System.IO.Path]::GetTempPath()) ("mukyu-refresh-" + [guid]::NewGuid().ToString("N"))
New-Item -ItemType Directory -Force $tmp | Out-Null
try {
    $run = Invoke-RestMethod -Uri "https://api.github.com/repos/$Repo/actions/runs/$RunId" -Headers $headers -Method Get
    Assert-True ($run.status -eq "completed" -and $run.conclusion -eq "success") "Build run $RunId is not successful ($($run.status)/$($run.conclusion))"

    $wanted = @("Windows-Installer", "win-stage-x64", "win-stage-x86", "win-stage-arm64")
    $artifacts = (Invoke-RestMethod -Uri "https://api.github.com/repos/$Repo/actions/runs/$RunId/artifacts?per_page=100" -Headers $headers -Method Get).artifacts
    $dirs = @{}
    foreach ($name in $wanted) {
        $artifact = $artifacts | Where-Object { $_.name -eq $name } | Select-Object -First 1
        Assert-True ($null -ne $artifact) "Run $RunId is missing artifact $name"
        Assert-True (-not $artifact.expired) "Artifact $name has expired"
        $zip = Join-Path $tmp ($name + ".zip")
        curl.exe -fsSL --retry 3 -H "Authorization: Bearer $Token" -o $zip $artifact.archive_download_url
        Assert-True ($LASTEXITCODE -eq 0) "Could not download artifact $name"
        $dir = Join-Path $tmp $name
        Expand-Archive -Path $zip -DestinationPath $dir -Force
        $dirs[$name] = $dir
    }

    $installerDir = $dirs["Windows-Installer"]
    $versionFile = Find-File $installerDir "VERSION"
    Assert-True ($null -ne $versionFile) "Windows-Installer artifact has no VERSION file"
    $built = (Get-Content -Raw $versionFile.FullName).Trim()
    Assert-True ($built -eq $version) "Built version $built does not match tag $Tag"
    $setupNames = @("Mukyu_Launcher_Setup.exe", "Mukyu_Launcher_Setup_arm64.exe", "Mukyu_Launcher_Setup_x86.exe")
    $setups = @{}
    foreach ($name in $setupNames) {
        $f = Find-File $installerDir $name
        Assert-True ($null -ne $f) "Windows-Installer artifact is missing $name"
        $setups[$name] = $f.FullName
    }

    $stages = @{}
    foreach ($arch in @("x64", "x86", "arm64")) {
        $f = Find-File $dirs["win-stage-$arch"] "MukyuLauncher.exe"
        Assert-True ($null -ne $f) "win-stage-$arch artifact has no MukyuLauncher.exe"
        $stages[$arch] = $f.DirectoryName
    }

    foreach ($arch in @("x64", "x86")) {
        $src = $stages[$arch]
        $dst = Join-Path $root $arch
        Assert-True (Test-Path $dst) "Missing repository folder $dst"
        Get-ChildItem -Path $dst -Force | Where-Object { $_.Name -notin @("README.txt", "DISCLOSURE.md") } | Remove-Item -Recurse -Force
        Copy-Item -Path (Join-Path $src "*") -Destination $dst -Recurse -Force
    }

    $changes = git -C $root status --porcelain -- x64 x86
    if ($changes) {
        git -C $root add -- x64 x86
        Assert-True ($LASTEXITCODE -eq 0) "git add failed"
        $message = @"
Refresh the bundled x64 and x86 builds for $Tag from run $RunId.

🤖 Generated with Freebuff
Co-Authored-By: Freebuff <noreply@freebuff.com>
"@
        git -C $root -c user.name="MysticEnvixity" -c user.email="MysticEnvixity@users.noreply.github.com" commit -m $message
        Assert-True ($LASTEXITCODE -eq 0) "git commit failed"
    } else {
        Write-Host "No changes in x64 or x86 folders"
    }

    $head = (git -C $root rev-parse HEAD).Trim()
    git -C $root tag -f $Tag $head | Out-Null
    Assert-True ($LASTEXITCODE -eq 0) "git tag failed"
    if (-not $SkipPush) {
        git -C $root push origin "HEAD:main"
        Assert-True ($LASTEXITCODE -eq 0) "git push main failed"
        git -C $root push --force origin "refs/tags/$Tag"
        Assert-True ($LASTEXITCODE -eq 0) "git push tag failed"
    }

    $release = Invoke-RestMethod -Uri "https://api.github.com/repos/$Repo/releases/tags/$Tag" -Headers $headers -Method Get
    foreach ($asset in $release.assets) {
        Invoke-RestMethod -Uri "https://api.github.com/repos/$Repo/releases/assets/$($asset.id)" -Headers $headers -Method Delete | Out-Null
    }
    $assetsOut = Join-Path $tmp "release-assets"
    New-Item -ItemType Directory -Force $assetsOut | Out-Null
    foreach ($name in $setupNames) {
        $file = $setups[$name]
        Copy-Item $file (Join-Path $assetsOut $name) -Force
        $uri = "https://uploads.github.com/repos/$Repo/releases/$($release.id)/assets?name=$name"
        curl.exe -fsS -X POST -H "Authorization: Bearer $Token" -H "Accept: application/vnd.github+json" -H "X-GitHub-Api-Version: 2022-11-28" -H "Content-Type: application/octet-stream" --data-binary "@$file" $uri -o (Join-Path $tmp "upload-$name.json")
        Assert-True ($LASTEXITCODE -eq 0) "Could not upload $name"
        $hash = (Get-FileHash -Path $file -Algorithm SHA256).Hash.ToLowerInvariant()
        Write-Host "Uploaded $name ($((Get-Item $file).Length) bytes, sha256 $hash)"
    }

    $after = Invoke-RestMethod -Uri "https://api.github.com/repos/$Repo/releases/tags/$Tag" -Headers $headers -Method Get
    $afterNames = @($after.assets | ForEach-Object { $_.name })
    Assert-True ($afterNames.Count -eq 3) "Release $Tag must have 3 assets after refresh, found $($afterNames.Count)"
    foreach ($name in $setupNames) {
        Assert-True ($afterNames -contains $name) "Release $Tag is missing $name after refresh"
    }

    if ($ReleaseBodyFile) {
        $bodyPath = (Resolve-Path $ReleaseBodyFile).Path
        $bodyText = [System.IO.File]::ReadAllText($bodyPath)
        $payload = @{ body = $bodyText } | ConvertTo-Json -Depth 5
        $payloadBytes = [System.Text.Encoding]::UTF8.GetBytes($payload)
        Invoke-RestMethod -Uri "https://api.github.com/repos/$Repo/releases/$($release.id)" -Headers $headers -Method Patch -Body $payloadBytes -ContentType "application/json; charset=utf-8" | Out-Null
        Write-Host "Updated release notes from $bodyPath"
    }

    if (-not $SkipVerify) {
        & (Join-Path $PSScriptRoot "verify_release.ps1") -Tag $Tag -Repo $Repo -Token $Token -AssetsDir $assetsOut -StageX64 ($stages["x64"]) -StageX86 ($stages["x86"]) -StageArm64 ($stages["arm64"])
    }

    Write-Host "PASS release refresh: $Tag from run $RunId"
} finally {
    Remove-Item -Recurse -Force $tmp -ErrorAction SilentlyContinue
}
