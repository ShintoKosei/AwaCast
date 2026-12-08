param(
    [string]$Version = '1.0.0',
    [ValidateSet('all', 'build', 'package')]
    [string]$Stage = 'all',
    [switch]$SkipFetchMediaMtx
)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$distDir = Join-Path $root 'dist'
$releaseDir = Join-Path $root 'desktop\build\windows\x64\runner\Release'
New-Item -ItemType Directory -Force -Path $distDir | Out-Null

$required = @(
    'awacast-desktop.exe',
    'awacast-core.exe',
    'flutter_windows.dll',
    'awacast-dshow-vcam.dll',
    'awacast-mf-vcam.dll',
    'avcodec-63.dll',
    'avformat-63.dll',
    'avutil-61.dll',
    'swresample-7.dll',
    'swscale-10.dll',
    'adb\adb.exe',
    'adb\AdbWinApi.dll',
    'adb\AdbWinUsbApi.dll',
    'mediamtx\mediamtx.exe',
    'mediamtx\LICENSE',
    'data\app.so'
)

function Assert-ReleaseBundle {
    foreach ($rel in $required) {
        $full = Join-Path $releaseDir $rel
        if (-not (Test-Path $full)) {
            throw "Missing required Release artifact: $full"
        }
    }
    Write-Host "Release bundle verified ($($required.Count) required artifacts present)."
}

if ($Stage -in @('all', 'build')) {
    # 1. Ensure MediaMTX binary & LICENSE exist
    if (-not $SkipFetchMediaMtx) {
        & (Join-Path $root 'scripts\fetch-mediamtx.ps1')
    }

    # 2. Import MSVC x64 environment when cl.exe is not already on PATH
    if (-not (Get-Command cl.exe -ErrorAction SilentlyContinue)) {
        $vsdev = $env:VSDEVCMD_BAT
        if (-not $vsdev -or -not (Test-Path $vsdev)) {
            $vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\vswhere.exe'
            if (Test-Path $vswhere) {
                $vsInstall = & $vswhere -latest -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath 2>$null
                if ($vsInstall) {
                    $candidate = Join-Path $vsInstall 'Common7\Tools\VsDevCmd.bat'
                    if (Test-Path $candidate) { $vsdev = $candidate }
                }
            }
        }
        if ($vsdev -and (Test-Path $vsdev)) {
            $lines = & cmd.exe /d /s /c "`"$vsdev`" -arch=x64 -host_arch=x64 >nul && set"
            foreach ($line in $lines) {
                if ($line -match '^([^=]+)=(.*)$') {
                    Set-Item -Path "Env:$($matches[1])" -Value $matches[2]
                }
            }
        }
    }

    # 3. Build Rust awacast-core Release
    Write-Host '=== Building awacast-core (release) ==='
    Push-Location (Join-Path $root 'core')
    cargo build --release
    if ($LASTEXITCODE -ne 0) { throw "cargo build --release failed ($LASTEXITCODE)" }
    Pop-Location

    # 4. Build Flutter Windows Release (CMake bundles awacast-core, required FFmpeg DLLs, native vcam DLLs, adb, mediamtx)
    Write-Host '=== Building Flutter Windows (release) ==='
    Push-Location (Join-Path $root 'desktop')
    flutter build windows --release
    if ($LASTEXITCODE -ne 0) { throw "flutter build windows --release failed ($LASTEXITCODE)" }
    Pop-Location

    # 5. Strip unused FFmpeg DLLs or debug/link leftovers from staging dir
    Get-ChildItem -Path (Join-Path $releaseDir '*') -Include 'avdevice-*.dll','avfilter-*.dll','postproc-*.dll','*.pdb','*.lib','*.exp','ffmpeg.exe','ffprobe.exe','ffplay.exe' -File -ErrorAction SilentlyContinue | Remove-Item -Force
    Assert-ReleaseBundle
}

if ($Stage -in @('all', 'package')) {
    # Package uses existing awacast-core.exe & awacast-desktop.exe in $releaseDir verbatim
    # (preserving any Authenticode signatures applied between -Stage build and -Stage package).
    Assert-ReleaseBundle

    # Write one-click register/unregister helper scripts for Portable ZIP users
    Set-Content -Path (Join-Path $releaseDir 'register-vcam.bat') -Encoding ASCII -Value "@echo off`r`nregsvr32 /s `"%~dp0awacast-dshow-vcam.dll`"`r`nif errorlevel 1 goto :fail`r`nregsvr32 /s `"%~dp0awacast-mf-vcam.dll`"`r`nif errorlevel 1 goto :fail`r`necho AwaCast Virtual Camera registered.`r`npause`r`nexit /b 0`r`n:fail`r`necho Registration failed. Please right-click and choose Run as administrator.`r`npause`r`nexit /b 1`r`n"
    Set-Content -Path (Join-Path $releaseDir 'unregister-vcam.bat') -Encoding ASCII -Value "@echo off`r`nregsvr32 /u /s `"%~dp0awacast-dshow-vcam.dll`"`r`nif errorlevel 1 goto :fail`r`nregsvr32 /u /s `"%~dp0awacast-mf-vcam.dll`"`r`nif errorlevel 1 goto :fail`r`necho AwaCast Virtual Camera unregistered.`r`npause`r`nexit /b 0`r`n:fail`r`necho Unregistration failed. Please right-click and choose Run as administrator.`r`npause`r`nexit /b 1`r`n"

    # 6. Create Portable ZIP (maximum compression)
    $zipOut = Join-Path $distDir 'AwaCast-Desktop-win64-portable.zip'
    if (Test-Path $zipOut) { Remove-Item $zipOut -Force }
    Compress-Archive -Path (Join-Path $releaseDir '*') -DestinationPath $zipOut -CompressionLevel Optimal
    Write-Host "Created portable archive: $zipOut ($([math]::Round((Get-Item $zipOut).Length / 1MB, 2)) MB)"

    # 7. Compile NSIS installer if makensis is installed
    $makensis = (Get-Command makensis -ErrorAction SilentlyContinue | Select-Object -ExpandProperty Source)
    if (-not $makensis) {
        $makensis = @(
            'C:\Program Files (x86)\NSIS\makensis.exe',
            'C:\Program Files\NSIS\makensis.exe',
            (Join-Path $env:LOCALAPPDATA 'tauri\NSIS\makensis.exe'),
            (Join-Path $env:USERPROFILE 'scoop\apps\nsis\current\makensis.exe')
        ) | Where-Object { Test-Path $_ } | Select-Object -First 1
    }

    if ($makensis) {
        $setupOut = Join-Path $distDir 'AwaCast-Desktop-win64-setup.exe'
        $nsiPath = Join-Path $root 'packaging\awacast-desktop.nsi'
        & $makensis /INPUTCHARSET UTF8 "/DAPP_VERSION=$Version" "/DRELEASE_DIR=$releaseDir" "/DOUT_FILE=$setupOut" $nsiPath
        if ($LASTEXITCODE -ne 0) { throw "makensis failed ($LASTEXITCODE)" }
        Write-Host "Created NSIS installer: $setupOut ($([math]::Round((Get-Item $setupOut).Length / 1MB, 2)) MB)"
    } else {
        Write-Host 'NSIS (makensis) not found. Install via: winget install NSIS.NSIS'
    }
}
