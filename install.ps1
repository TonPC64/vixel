# Universal Windows PowerShell installer for vixel (x86_64)
# Works seamlessly with both Public repositories and Private repositories (via GITHUB_TOKEN / gh CLI).
#
# Usage:
#   irm https://raw.githubusercontent.com/TonPC64/vixel/main/install.ps1 | iex

$ErrorActionPreference = "Stop"

$Repo = if ($env:VIXEL_REPO) { $env:VIXEL_REPO } else { "TonPC64/vixel" }
$Version = if ($env:VIXEL_VERSION) { $env:VIXEL_VERSION } else { "latest" }
$Token = if ($env:GITHUB_TOKEN) { $env:GITHUB_TOKEN } elseif ($env:GH_TOKEN) { $env:GH_TOKEN } else { "" }
$AssetBase = "vixel-windows-x86_64"
$Archive = "$AssetBase.zip"

$BaseUrl = if ($Version -eq "latest") {
    "https://github.com/$Repo/releases/latest/download"
} else {
    $Tag = if ($Version.StartsWith("v")) { $Version } else { "v$Version" }
    "https://github.com/$Repo/releases/download/$Tag"
}

$InstallDir = if ($env:VIXEL_INSTALL_DIR) { $env:VIXEL_INSTALL_DIR } else { Join-Path $HOME ".vixel\bin" }
$TmpDir = Join-Path ([System.IO.Path]::GetTempPath()) ("vixel-install-" + [System.Guid]::NewGuid().ToString("N"))
New-Item -ItemType Directory -Force -Path $TmpDir | Out-Null

try {
    $ZipPath = Join-Path $TmpDir $Archive
    $SumsPath = Join-Path $TmpDir "SHA256SUMS.txt"
    $Downloaded = $false

    Write-Host "==> Downloading $Archive ($Version)..." -ForegroundColor Green
    try {
        Invoke-WebRequest -Uri "$BaseUrl/$Archive" -OutFile $ZipPath -ErrorAction Stop
        try { Invoke-WebRequest -Uri "$BaseUrl/SHA256SUMS.txt" -OutFile $SumsPath -ErrorAction Stop } catch {}
        $Downloaded = $true
    } catch {
        if ($Token) {
            $RelApi = if ($Version -eq "latest") {
                "https://api.github.com/repos/$Repo/releases/latest"
            } else {
                $Tag = if ($Version.StartsWith("v")) { $Version } else { "v$Version" }
                "https://api.github.com/repos/$Repo/releases/tags/$Tag"
            }
            $Headers = @{ Authorization = "Bearer $Token"; Accept = "application/vnd.github+json" }
            $Rel = Invoke-RestMethod -Uri $RelApi -Headers $Headers
            $ZipAsset = $Rel.assets | Where-Object { $_.name -eq $Archive } | Select-Object -First 1
            if ($ZipAsset) {
                Invoke-WebRequest -Uri $ZipAsset.url -Headers @{ Authorization = "Bearer $Token"; Accept = "application/octet-stream" } -OutFile $ZipPath
                $SumsAsset = $Rel.assets | Where-Object { $_.name -eq "SHA256SUMS.txt" } | Select-Object -First 1
                if ($SumsAsset) {
                    Invoke-WebRequest -Uri $SumsAsset.url -Headers @{ Authorization = "Bearer $Token"; Accept = "application/octet-stream" } -OutFile $SumsPath
                }
                $Downloaded = $true
            }
        }
        if (-not $Downloaded -and (Get-Command gh -ErrorAction SilentlyContinue)) {
            if ($Version -eq "latest") {
                & gh release download -R $Repo -p $Archive -p "SHA256SUMS.txt" -D $TmpDir --clobber
            } else {
                $Tag = if ($Version.StartsWith("v")) { $Version } else { "v$Version" }
                & gh release download $Tag -R $Repo -p $Archive -p "SHA256SUMS.txt" -D $TmpDir --clobber
            }
            if (Test-Path $ZipPath) { $Downloaded = $true }
        }
    }

    if (-not $Downloaded) {
        throw "Failed to download $Archive from $Repo. If private, set GITHUB_TOKEN or run 'gh auth login'."
    }

    if (Test-Path $SumsPath) {
        $Match = Select-String -Path $SumsPath -Pattern " $Archive$" | Select-Object -First 1
        if ($Match) {
            $Expected = ($Match.Line -split "\s+")[0].ToLowerInvariant()
            $Actual = (Get-FileHash -Path $ZipPath -Algorithm SHA256).Hash.ToLowerInvariant()
            if ($Expected -ne $Actual) {
                throw "SHA256 mismatch for $Archive (expected $Expected, got $Actual)"
            }
            Write-Host "==> Verified SHA256 checksum ($Actual)" -ForegroundColor Green
        }
    }

    Expand-Archive -Path $ZipPath -DestinationPath $TmpDir -Force
    New-Item -ItemType Directory -Force -Path $InstallDir | Out-Null
    $ExeDest = Join-Path $InstallDir "vixel.exe"
    Copy-Item -Path (Join-Path $TmpDir "$AssetBase\vixel.exe") -Destination $ExeDest -Force
    $ServerExe = Join-Path $TmpDir "$AssetBase\vixel-server.exe"
    if (Test-Path $ServerExe) {
        $ServerDest = Join-Path $InstallDir "vixel-server.exe"
        Copy-Item -Path $ServerExe -Destination $ServerDest -Force
        Write-Host "==> Installed vixel-server to $ServerDest" -ForegroundColor Green
    }

    $UserPath = [Environment]::GetEnvironmentVariable("Path", "User")
    if ($UserPath -notlike "*$InstallDir*") {
        [Environment]::SetEnvironmentVariable("Path", "$InstallDir;$UserPath", "User")
        $env:Path = "$InstallDir;$env:Path"
        Write-Host "==> Added $InstallDir to User PATH" -ForegroundColor Green
    }

    Write-Host "==> Installed vixel to $ExeDest" -ForegroundColor Green
    & $ExeDest --version
} finally {
    Remove-Item -Recurse -Force -Path $TmpDir -ErrorAction SilentlyContinue
}
