# Dalang Harness Windows Installer (downloads prebuilt binary + verifies SHA-256)
param(
    [string]$Version = "latest"
)
$ErrorActionPreference = "Stop"
[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12

$Repo = "nuellpr/Dalang-Harness"
$Target = "x86_64-pc-windows-msvc"
$ArchiveName = "dalang-$Target.zip"
if ([string]::IsNullOrWhiteSpace($Version)) {
    $Version = "latest"
}
if ($Version -notmatch '^(latest|v?[0-9]+\.[0-9]+\.[0-9]+([.-][0-9A-Za-z]+)*)$') {
    throw "Format versi tidak valid: $Version (gunakan 'latest' atau semver seperti 'v0.1.0')."
}
if ($Version -eq "latest") {
    $BaseUrl = "https://github.com/$Repo/releases/latest/download"
} else {
    $Tag = if ($Version.StartsWith("v")) { $Version } else { "v$Version" }
    $BaseUrl = "https://github.com/$Repo/releases/download/$Tag"
}
$InstallDir = Join-Path $env:LOCALAPPDATA "dalang\bin"

$TmpDir = Join-Path ([System.IO.Path]::GetTempPath()) ("dalang-install-" + [Guid]::NewGuid().ToString("N"))
New-Item -ItemType Directory -Force -Path $TmpDir | Out-Null

try {
    $ZipPath = Join-Path $TmpDir $ArchiveName
    $SumsPath = Join-Path $TmpDir "SHA256SUMS.txt"

    Write-Host "Mengunduh $ArchiveName dari GitHub Releases..."
    Invoke-WebRequest -Uri "$BaseUrl/$ArchiveName" -OutFile $ZipPath -UseBasicParsing
    Invoke-WebRequest -Uri "$BaseUrl/SHA256SUMS.txt" -OutFile $SumsPath -UseBasicParsing

    $ExpectedLine = Get-Content $SumsPath | Where-Object { $_ -match ('^[0-9a-fA-F]{64}\s+\*?' + [regex]::Escape($ArchiveName) + '$') } | Select-Object -First 1
    if (-not $ExpectedLine) {
        throw "Checksum untuk $ArchiveName tidak ditemukan di SHA256SUMS.txt."
    }
    $ExpectedHash = ($ExpectedLine.Trim() -split '\s+')[0].ToLowerInvariant()
    $ActualHash = (Get-FileHash -Path $ZipPath -Algorithm SHA256).Hash.ToLowerInvariant()
    if ($ActualHash -ne $ExpectedHash) {
        throw "Verifikasi SHA-256 gagal! Expected=$ExpectedHash Actual=$ActualHash"
    }
    Write-Host "Checksum SHA-256 terverifikasi."

    $ExtractDir = Join-Path $TmpDir "extract"
    New-Item -ItemType Directory -Force -Path $ExtractDir | Out-Null
    Expand-Archive -Path $ZipPath -DestinationPath $ExtractDir -Force
    $BinSrc = Join-Path $ExtractDir "dalang.exe"
    if (-not (Test-Path $BinSrc)) {
        throw "Binary dalang.exe tidak ditemukan di dalam arsip."
    }
    New-Item -ItemType Directory -Force -Path $InstallDir | Out-Null
    $DestBin = Join-Path $InstallDir "dalang.exe"
    $OldBin = Join-Path $InstallDir ("dalang.exe.old." + [Guid]::NewGuid().ToString("N"))
    $StageBin = Join-Path $InstallDir ("dalang.exe.tmp." + [Guid]::NewGuid().ToString("N"))
    Copy-Item -Path $BinSrc -Destination $StageBin -Force
    if (Test-Path $DestBin) {
        Move-Item -Path $DestBin -Destination $OldBin -Force
    }
    Move-Item -Path $StageBin -Destination $DestBin -Force
    Remove-Item -Path $OldBin -Force -ErrorAction SilentlyContinue

    $UserPath = [Environment]::GetEnvironmentVariable("Path", "User")
    if (-not $UserPath) { $UserPath = "" }
    $PathParts = $UserPath -split ';' | Where-Object { $_ }
    if ($PathParts -notcontains $InstallDir) {
        $NewPath = ($PathParts + $InstallDir) -join ';'
        [Environment]::SetEnvironmentVariable("Path", $NewPath, "User")
        $env:Path = "$InstallDir;$env:Path"
        Write-Host "Menambahkan $InstallDir ke User PATH."
    }

    Write-Host "Dalang Harness terpasang di: $(Join-Path $InstallDir 'dalang.exe')"
    Write-Host "Jalankan 'dalang --version' (buka ulang terminal jika perintah belum dikenali)."
} finally {
    Remove-Item -Recurse -Force $TmpDir -ErrorAction SilentlyContinue
}
