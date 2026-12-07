param(
    [string]$TargetDir = (Join-Path (Split-Path -Parent $PSScriptRoot) 'third_party\mediamtx'),
    [string]$Proxy = $env:HTTPS_PROXY,
    [switch]$Force
)

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'

$exePath = Join-Path $TargetDir 'mediamtx.exe'
$licensePath = Join-Path $TargetDir 'LICENSE'

if (-not $Force -and (Test-Path $exePath) -and (Test-Path $licensePath)) {
    Write-Host "MediaMTX already present at $exePath (skipping download)."
    exit 0
}

$irmParams = @{
    Uri        = 'https://api.github.com/repos/bluenviron/mediamtx/releases/latest'
    Headers    = @{ 'User-Agent' = 'awacast-mediamtx-fetcher' }
    TimeoutSec = 25
}
if ($Proxy) { $irmParams['Proxy'] = $Proxy }

$release = Invoke-RestMethod @irmParams
$tag = $release.tag_name
$asset = $release.assets | Where-Object { $_.name -match 'windows_amd64\.zip$' } | Select-Object -First 1
if (-not $asset) {
    throw "Could not find windows_amd64.zip asset in bluenviron/mediamtx release $tag"
}

Write-Host "Fetching MediaMTX $tag ($($asset.name))..."
$downloadDir = Join-Path $env:TEMP 'awacast-downloads'
New-Item -ItemType Directory -Force -Path $downloadDir, $TargetDir | Out-Null
$zipPath = Join-Path $downloadDir $asset.name

$curlArgs = @('-L', '--retry', '3', '--connect-timeout', '20', '-s', '-o', $zipPath, $asset.browser_download_url)
if ($Proxy) { $curlArgs = @('--proxy', $Proxy) + $curlArgs }
& curl.exe @curlArgs
if ($LASTEXITCODE -ne 0 -or -not (Test-Path $zipPath)) {
    throw "Failed to download $($asset.browser_download_url) (exit=$LASTEXITCODE)"
}

$tmpDir = Join-Path $env:TEMP "mediamtx_extract_$tag"
if (Test-Path $tmpDir) { Remove-Item -Recurse -Force $tmpDir }
Expand-Archive -Path $zipPath -DestinationPath $tmpDir -Force

$extractedExe = Get-ChildItem -Path $tmpDir -Recurse -Filter 'mediamtx.exe' | Select-Object -First 1
$extractedLicense = Get-ChildItem -Path $tmpDir -Recurse -Filter 'LICENSE' | Select-Object -First 1
if (-not $extractedExe) {
    throw "mediamtx.exe not found inside $($asset.name)"
}

Copy-Item -Path $extractedExe.FullName -Destination $exePath -Force
if ($extractedLicense) {
    Copy-Item -Path $extractedLicense.FullName -Destination $licensePath -Force
}
Set-Content -Path (Join-Path $TargetDir 'VERSION.txt') -Value $tag -Encoding ASCII
Remove-Item -Recurse -Force $tmpDir

$sizeMb = [math]::Round((Get-Item $exePath).Length / 1MB, 2)
Write-Host "Installed MediaMTX $tag -> $exePath ($sizeMb MB)"
