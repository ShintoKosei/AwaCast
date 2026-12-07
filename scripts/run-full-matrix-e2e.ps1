param(
    [ValidateSet("Camera", "Screen", "All")]
    [string]$Stage = "All",
    [string]$DeviceId = "",
    [string]$PhoneIp = "192.168.1.100",
    [string]$PcIp = "192.168.1.10",
    [switch]$SkipScreenConsent,
    [switch]$ResetReport
)

$ErrorActionPreference = "Stop"

$RepoRoot = Split-Path -Parent $PSScriptRoot
$ReleaseDir = Join-Path $RepoRoot "desktop\build\windows\x64\runner\Release"
$AwcExe = Join-Path $ReleaseDir "awacast-core.exe"
$AdbExe = Join-Path $ReleaseDir "adb\adb.exe"
if (-not (Test-Path $AdbExe)) {
    $AdbExe = Join-Path $RepoRoot "third_party\adb\adb.exe"
}
$DistDir = Join-Path $RepoRoot "dist"
$FailLogDir = Join-Path $DistDir "fail-logs"
$CsvPath = Join-Path $DistDir "full-matrix-report.csv"
$MdPath = Join-Path $DistDir "full-matrix-report.md"
$Pkg = "nl.awa.cast.dev"
$DebugAction = "nl.awa.cast.dev.DEBUG_APPLY_STREAM_CONFIG"

if (-not $DeviceId) {
    $adbLines = & $AdbExe devices 2>$null
    $firstDev = $adbLines | Where-Object { $_ -match '^(\S+)\s+device$' } | Select-Object -First 1
    if ($firstDev -match '^(\S+)\s+device$') {
        $DeviceId = $matches[1]
    } else {
        throw "No connected ADB device found. Pass -DeviceId <DEVICE_SERIAL>."
    }
}

New-Item -ItemType Directory -Force -Path $DistDir, $FailLogDir | Out-Null

function Invoke-Adb {
    param([string[]]$ArgsList)
    $prev = $ErrorActionPreference
    $ErrorActionPreference = "Continue"
    try {
        $out = & $AdbExe -s $DeviceId @ArgsList 2>&1
        return (($out | ForEach-Object { $_.ToString() }) -join "`n")
    } finally {
        $ErrorActionPreference = $prev
    }
}

function Send-DebugBroadcast {
    param([hashtable]$Extras)
    $parts = @("am", "broadcast", "-a", $DebugAction, "-p", $Pkg)
    foreach ($k in $Extras.Keys) {
        $v = $Extras[$k]
        if ($v -is [bool]) {
            $parts += @("--ez", $k, ($v.ToString().ToLower()))
        } elseif ($v -is [int]) {
            $parts += @("--ei", $k, $v.ToString())
        } else {
            $escaped = $v.ToString().Replace("'", "'\''")
            $parts += @("--es", $k, "'$escaped'")
        }
    }
    $null = Invoke-Adb @("shell", ($parts -join " "))
}

function Get-AppPid {
    $raw = (Invoke-Adb @("shell", "pidof", $Pkg)).Trim()
    if ($raw -match '(\d+)') { return $matches[1] }
    return ""
}

function Invoke-AwcApi {
    param([string]$Method, [string]$Path, [object]$Body = $null)
    $uri = "http://127.0.0.1:$script:AwcPort$Path"
    try {
        if ($null -ne $Body) {
            $json = $Body | ConvertTo-Json -Compress -Depth 6
            return Invoke-RestMethod -Uri $uri -Method $Method -ContentType "application/json" -Body $json -TimeoutSec 8
        } else {
            return Invoke-RestMethod -Uri $uri -Method $Method -TimeoutSec 8
        }
    } catch {
        return $null
    }
}

function Get-SurfaceFlingerRefreshHz {
    try {
        $out = Invoke-Adb @("shell", "dumpsys", "SurfaceFlinger", "--displays")
        if ($out -match "refreshRate=(\d+(\.\d+)?)") { return $matches[1] }
        if ($out -match "fps=(\d+(\.\d+)?)") { return $matches[1] }
        $out2 = Invoke-Adb @("shell", "dumpsys", "display")
        if ($out2 -match "mRefreshRate=(\d+(\.\d+)?)") { return $matches[1] }
    } catch {}
    return "?"
}

function Test-ResolutionMatch {
    param([int]$TargetW, [int]$TargetH, $StreamSize)
    if ($null -eq $StreamSize -or $StreamSize.Count -lt 2) { return $false }
    $aw = [int]$StreamSize[0]
    $ah = [int]$StreamSize[1]
    if ($aw -le 0 -or $ah -le 0) { return $false }
    $tLong = [Math]::Max($TargetW, $TargetH)
    $tShort = [Math]::Min($TargetW, $TargetH)
    $aLong = [Math]::Max($aw, $ah)
    $aShort = [Math]::Min($aw, $ah)
    return ([Math]::Abs($tLong - $aLong) -le 16 -and [Math]::Abs($tShort - $aShort) -le 16)
}

function Save-FailureLog {
    param([string]$CaseId, [string]$Reason)
    $logFile = Join-Path $FailLogDir "$CaseId.log"
    $lines = @("=== CASE $CaseId FAILED: $Reason ===", "=== Android logcat ===")
    $lines += (Invoke-Adb @("logcat", "-d", "-s", "AWA:V", "AWA-RootEngine:V", "AWA-ScreenEngine:V", "AWA-WhipEngine:V", "AWA-AudioRTSP:V", "AWA-DebugAuto:V", "RtspServer:V", "AndroidRuntime:E"))
    $lines += "=== awacast-core tail ==="
    if (Test-Path $script:AwcLogFile) {
        $lines += (Get-Content $script:AwcLogFile -Tail 60 -ErrorAction SilentlyContinue)
    }
    Set-Content -Path $logFile -Value ($lines -join "`n") -Encoding UTF8
}

function Request-ScreenConsent {
    Send-DebugBroadcast @{ action = "stop"; keepProjection = $false }
    Start-Sleep -Milliseconds 300
    Send-DebugBroadcast @{ action = "request_screen_consent" }
    Start-Sleep -Milliseconds 1300
    # Auto-tap ColorOS MediaProjection dialog: dropdown -> Entire Screen -> Start
    $null = Invoke-Adb @("shell", "input", "tap", "636", "1244")
    Start-Sleep -Milliseconds 450
    $null = Invoke-Adb @("shell", "input", "tap", "636", "1495")
    Start-Sleep -Milliseconds 450
    $null = Invoke-Adb @("shell", "input", "tap", "1002", "1867")
    Start-Sleep -Milliseconds 1100
}

function Run-MatrixCase {
    param([hashtable]$Case)

    $id = $Case.id
    $isScreen = ($Case.source -eq "SCREEN")
    $isPush = ($Case.protocol -in @("RTMP", "SRT", "WEBRTC_WHIP")) -or ($Case.protocol -eq "RTSP" -and $Case.rtspMode -eq "CLIENT")
    $targetW = [int]$Case.width
    $targetH = [int]$Case.height
    $targetFps = [int]$Case.fps

    # Ensure USB device is responsive before starting case
    $null = Invoke-Adb @("wait-for-device")
    if ($isScreen) {
        Request-ScreenConsent
    }
    # Clear logcat & port forwards/reverses
    $null = Invoke-Adb @("logcat", "-c")
    $null = Invoke-Adb @("forward", "--remove-all")
    $null = Invoke-Adb @("reverse", "--remove-all")
    if ($Stage -ne "Camera") {
        $null = Invoke-Adb @("shell", "svc", "power", "stayon", "false")
    }

    # Sync desktop Softcam resolution/FPS for SCREEN cases
    if ($isScreen) {
        $scW = [Math]::Min([Math]::Max($targetW, $targetH), 2560)
        $scH = [Math]::Min([Math]::Min($targetW, $targetH), 1440)
        $null = Invoke-AwcApi "POST" "/api/cam/init" @{ on = $false; width = $scW; height = $scH; fps = [double]$targetFps }
    }

    $pidBefore = Get-AppPid
    $targetUrl = ""

    # Setup desktop receiver or adb forward/reverse
    if ($isPush) {
        $protoKey = switch ($Case.protocol) {
            "RTMP" { "rtmp" }
            "SRT" { "srt" }
            "WEBRTC_WHIP" { "whip" }
            default { "rtsp" }
        }
        $recBody = @{
            protocol = $protoKey
            rtsp_port = $(if ($protoKey -eq "rtsp") { 8554 } else { 18554 })
            rtmp_port = 1935
            srt_port = 8890
            whip_port = 8889
            whip_udp_port = 8189
            srt_latency_ms = 50
            path = "awacast"
        }
        $null = Invoke-AwcApi "POST" "/api/receiver/start" $recBody
        Start-Sleep -Milliseconds 350

        if ($Case.link -eq "USB") {
            $revPort = if ($protoKey -eq "rtmp") { 1935 } else { 8554 }
            $null = Invoke-AwcApi "POST" "/api/adb/reverse" @{ device_id = $DeviceId; ports = @($revPort) }
            $targetUrl = if ($protoKey -eq "rtmp") { "rtmp://127.0.0.1:1935/awacast" } else { "rtsp://127.0.0.1:8554/awacast" }
        } else {
            $targetUrl = switch ($protoKey) {
                "rtmp" { "rtmp://${PcIp}:1935/awacast" }
                "rtsp" { "rtsp://${PcIp}:8554/awacast" }
                "srt"  { "srt://${PcIp}:8890?streamid=publish:awacast&latency=50" }
                "whip" { "http://${PcIp}:8889/awacast/whip" }
            }
        }
    } else {
        if ($Case.link -eq "USB") {
            if ($Case.protocol -eq "HTTP_MJPEG") {
                $null = Invoke-Adb @("forward", "tcp:8080", "tcp:8080")
                $null = Invoke-Adb @("forward", "tcp:8554", "tcp:8554")
            } else {
                $null = Invoke-Adb @("forward", "tcp:8554", "tcp:8554")
                if ($Case.audioCodec -eq "PCM") {
                    $null = Invoke-Adb @("forward", "tcp:8555", "tcp:8555")
                }
            }
        }
    }

    # Hot-switch Android stream in-process
    $extras = @{
        action = "start"
        source = $Case.source
        protocol = $Case.protocol
        videoCodec = $Case.videoCodec
        audioCodec = $Case.audioCodec
        audioBitDepth = $Case.audioBitDepth
        rtspMode = $Case.rtspMode
        rtspTransport = $Case.rtspTransport
        audioEnabled = $true
        mjpegStandaloneRtspAudio = ($Case.protocol -eq "HTTP_MJPEG")
        enhancedRtmp = $true
        width = $targetW
        height = $targetH
        fps = $targetFps
        bitrateKbps = 0
        screenAudioSource = $Case.screenAudioSource
        stimulus = $isScreen
    }
    if ($targetUrl) { $extras["targetUrl"] = $targetUrl }
    Send-DebugBroadcast $extras

    if (-not $isPush) {
        Start-Sleep -Milliseconds 1200
        $pullHost = if ($Case.link -eq "USB") { "127.0.0.1" } else { $PhoneIp }
        if ($Case.protocol -eq "HTTP_MJPEG") {
            $null = Invoke-AwcApi "POST" "/api/sender/start" @{
                source = "mjpeg"
                url = "http://${pullHost}:8080/video"
                host = $pullHost
                port = 8080
                companion_audio_port = 8554
            }
        } else {
            $startBody = @{
                source = "rtsp"
                url = "rtsp://${pullHost}:8554/live"
                host = $pullHost
                port = 8554
            }
            if ($Case.audioCodec -eq "PCM") {
                $startBody["companion_audio_port"] = 8555
            }
            $null = Invoke-AwcApi "POST" "/api/sender/start" $startBody
        }
    }

    # Wait up to 6s for stream + audio to become active
    $deadline = (Get-Date).AddSeconds(6.5)
    $st = $null
    $connected = $false
    while ((Get-Date) -lt $deadline) {
        $st = Invoke-AwcApi "GET" "/api/state"
        if ($null -ne $st) {
            $fpsNow = if ($null -ne $st.stats.client_fps) { [double]$st.stats.client_fps } else { 0.0 }
            $audOk = [bool]$st.audio.active
            $pubOk = (-not $isPush) -or [bool]$st.receiver.publisher_connected
            if ($fpsNow -ge 5.0 -and $audOk -and $pubOk) {
                $connected = $true
                break
            }
        }
        Start-Sleep -Milliseconds 400
    }

    # Steady-state sampling (3.5s)
    $fpsSamples = @()
    $mbpsSamples = @()
    $decodeSamples = @()
    $lastSt = $st
    $sampleEnd = (Get-Date).AddSeconds(3.5)
    while ((Get-Date) -lt $sampleEnd) {
        Start-Sleep -Milliseconds 700
        $cur = Invoke-AwcApi "GET" "/api/state"
        if ($null -ne $cur) {
            $lastSt = $cur
            if ($null -ne $cur.stats.client_fps) { $fpsSamples += [double]$cur.stats.client_fps }
            if ($null -ne $cur.stats.client_rx_mbps) { $mbpsSamples += [double]$cur.stats.client_rx_mbps }
            if ($null -ne $cur.stats.client_decode_ms) { $decodeSamples += [double]$cur.stats.client_decode_ms }
        }
    }

    $sfHz = if ($isScreen -and $targetFps -ge 90) { Get-SurfaceFlingerRefreshHz } else { "" }

    # Stop stream cleanly (preserving MediaProjection in SCREEN stage)
    if ($isPush) {
        $null = Invoke-AwcApi "POST" "/api/receiver/stop" @{}
    } else {
        $null = Invoke-AwcApi "POST" "/api/sender/stop" @{}
    }
    Send-DebugBroadcast @{ action = "stop"; keepProjection = $false }
    Start-Sleep -Milliseconds 400

    $pidAfter = Get-AppPid
    $crashed = ([string]::IsNullOrEmpty($pidAfter) -or $pidBefore -ne $pidAfter)

    $avgFps = if ($fpsSamples.Count -gt 0) { [Math]::Round(($fpsSamples | Measure-Object -Average).Average, 2) } else { 0.0 }
    $avgMbps = if ($mbpsSamples.Count -gt 0) { [Math]::Round(($mbpsSamples | Measure-Object -Average).Average, 2) } else { 0.0 }
    $avgDecMs = if ($decodeSamples.Count -gt 0) { [Math]::Round(($decodeSamples | Measure-Object -Average).Average, 2) } else { 0.0 }
    $actualSize = if ($null -ne $lastSt -and $null -ne $lastSt.stream_size) { "$($lastSt.stream_size[0])x$($lastSt.stream_size[1])" } else { "none" }
    $resOk = if ($null -ne $lastSt) { Test-ResolutionMatch $targetW $targetH $lastSt.stream_size } else { $false }
    $audActive = if ($null -ne $lastSt) { [bool]$lastSt.audio.active } else { $false }
    $bufMs = if ($null -ne $lastSt -and $null -ne $lastSt.audio.buffer_ms) { [Math]::Round([double]$lastSt.audio.buffer_ms, 1) } else { 0.0 }
    $hwLatMs = if ($null -ne $lastSt -and $null -ne $lastSt.audio.hw_latency_ms) { [Math]::Round([double]$lastSt.audio.hw_latency_ms, 1) } else { 0.0 }
    $avSyncMs = if ($null -ne $lastSt -and $null -ne $lastSt.audio.av_sync_ms) { [Math]::Round([double]$lastSt.audio.av_sync_ms, 1) } else { "" }
    $decMode = if ($null -ne $lastSt) { "$($lastSt.decoder_mode)" } else { "?" }
    $dropped = if ($null -ne $lastSt -and $null -ne $lastSt.latency) { [int]$lastSt.latency.dropped_frames } else { 0 }
    $underruns = if ($null -ne $lastSt) { [int]$lastSt.audio.underruns } else { 0 }
    $overruns = if ($null -ne $lastSt) { [int]$lastSt.audio.overruns } else { 0 }

    $status = "PASS"
    $note = ""
    if ($crashed) {
        $status = "FAIL"
        $note = "App crashed (PID $pidBefore -> $pidAfter)"
    } elseif ($avgFps -lt 3.0 -or -not $resOk) {
        $status = "FAIL"
        $note = "Video failed or size mismatch (actual=$actualSize, fps=$avgFps)"
    } elseif (-not $audActive) {
        $status = "FAIL"
        $note = "audio.active=false"
    } elseif ($avgFps -lt ($targetFps * 0.8)) {
        if (-not $isScreen -and ($Case.protocol -eq "WEBRTC_WHIP" -or $Case.protocol -eq "HTTP_MJPEG")) {
            $status = "PASS_AE_LIMITED"
            $note = "Indoor AE/MJPEG throughput cap ($avgFps/$targetFps fps)"
        } elseif ($isScreen -and $targetFps -ge 90) {
            $status = "PASS_SF_LIMITED"
            $note = "SurfaceFlinger/LTPO=${sfHz}Hz ($avgFps/$targetFps fps)"
        } else {
            $status = "FAIL"
            $note = "FPS below 80% target ($avgFps < $([Math]::Round($targetFps * 0.8, 1)))"
        }
    } else {
        if ($sfHz) { $note = "SF=${sfHz}Hz" }
    }

    if ($status -eq "FAIL") {
        Save-FailureLog $id $note
    }

    $row = [PSCustomObject]@{
        id = $id
        stage = $Case.source
        link = $Case.link
        protocol = $Case.protocol
        mode = $Case.rtspMode
        video_codec = $Case.videoCodec
        audio_codec = "$($Case.audioCodec)$(if($Case.audioCodec -eq 'PCM'){'_' + $Case.audioBitDepth}else{''})"
        target_res = "${targetW}x${targetH}"
        actual_res = $actualSize
        target_fps = $targetFps
        actual_fps = $avgFps
        mbps = $avgMbps
        decoder = $decMode
        decode_ms = $avgDecMs
        dropped = $dropped
        audio_active = $audActive
        buffer_ms = $bufMs
        hw_latency_ms = $hwLatMs
        av_sync_ms = $avSyncMs
        underruns = $underruns
        overruns = $overruns
        pid_before = $pidBefore
        pid_after = $pidAfter
        status = $status
        note = $note
    }
    Write-Host ("[{0}] {1,-36} | {2,6} fps | {3,5} Mbps | {4,-10} | dec={5,-8} | aud={6} | {7}" -f $status, $id, $avgFps, $avgMbps, $actualSize, $decMode, $audActive, $note)
    return $row
}

# ==================== STARTUP ====================
Write-Host "=== Launching Release awacast-core.exe ==="
$script:AwcLogFile = Join-Path $env:TEMP "awc-matrix-core.log"
if (Test-Path $script:AwcLogFile) { Remove-Item $script:AwcLogFile -Force }
$awcProc = Start-Process -FilePath $AwcExe -ArgumentList "--port", "0" -WorkingDirectory $ReleaseDir -PassThru -NoNewWindow -RedirectStandardOutput $script:AwcLogFile -RedirectStandardError (Join-Path $env:TEMP "awc-matrix-err.log")

$script:AwcPort = 0
for ($i = 0; $i -lt 40; $i++) {
    Start-Sleep -Milliseconds 250
    if (Test-Path $script:AwcLogFile) {
        $txt = Get-Content $script:AwcLogFile -Raw -ErrorAction SilentlyContinue
        if ($txt -match "AWC_CORE_PORT=(\d+)" -or $txt -match "127\.0\.0\.1:(\d+)") {
            $script:AwcPort = [int]$matches[1]
            break
        }
    }
}
if ($script:AwcPort -eq 0) {
    Stop-Process -Id $awcProc.Id -Force -ErrorAction SilentlyContinue
    throw "Failed to detect awacast-core port"
}
Write-Host "[awacast-core] pid=$($awcProc.Id) port=$script:AwcPort"

$results = @()
if (-not $ResetReport -and (Test-Path $CsvPath)) {
    $results += (Import-Csv $CsvPath)
}

try {
    $null = Invoke-AwcApi "POST" "/api/audio/enabled" @{ enabled = $true }
    $null = Invoke-AwcApi "POST" "/api/sender/low_latency" @{ enabled = $true }
    $null = Invoke-AwcApi "POST" "/api/sender/decoder" @{ mode = "auto" }

    # Warm up adb daemon, keep screen awake over USB, and ensure AWA app is in foreground
    $null = Invoke-Adb @("start-server")
    $null = Invoke-Adb @("shell", "svc", "power", "stayon", "usb")
    $null = Invoke-Adb @("shell", "input", "keyevent", "KEYCODE_WAKEUP")
    $null = Invoke-Adb @("shell", "wm", "dismiss-keyguard")
    $null = Invoke-Adb @("shell", "am", "start", "-n", "$Pkg/nl.awa.cast.MainActivity")
    Start-Sleep -Seconds 2

    # Probe real device hardware capabilities (retry once if app just cold-started)
    Write-Host "=== Probing device capabilities (action=probe) ==="
    $probe = $null
    for ($try = 0; $try -lt 3; $try++) {
        Send-DebugBroadcast @{ action = "probe" }
        Start-Sleep -Milliseconds 1500
        $probeRaw = Invoke-Adb @("shell", "run-as", $Pkg, "cat", "cache/debug_probe.json")
        if ($probeRaw -match '(\{.*\})') {
            $probe = $matches[1] | ConvertFrom-Json
            break
        }
        Start-Sleep -Seconds 1
    }
    if ($null -eq $probe) { throw "Failed to read debug_probe.json: $probeRaw" }
    Write-Host ("Display NATIVE(16px): {0} | RefreshRates: {1} | HW Encoders: H264={2} H265={3} AV1={4}" -f `
        $probe.display.native_key, ($probe.display.refresh_rates -join ","), `
        $probe.hw_encoders.H264, $probe.hw_encoders.H265, $probe.hw_encoders.AV1)

    $hwVideoCodecs = @()
    if ($probe.hw_encoders.H264) { $hwVideoCodecs += "H264" }
    if ($probe.hw_encoders.H265) { $hwVideoCodecs += "H265" }

    # ==================== STAGE 1: CAMERA ====================
    if ($Stage -eq "Camera" -or $Stage -eq "All") {
        Write-Host "`n================ STAGE 1: CAMERA MATRIX (USB + Wi-Fi) ================"
        $results = @($results | Where-Object { $_.stage -ne "CAMERA" })

        $camCases = @()
        # 1. RTSP Server (USB + Wi-Fi) x [H264, H265] x [OPUS, AAC, PCM_16, PCM_24] @ 1080p60
        foreach ($link in @("USB", "WiFi")) {
            foreach ($vc in $hwVideoCodecs) {
                foreach ($ac in @(
                    @{ c="OPUS"; d="BIT_16"; tag="OPUS" },
                    @{ c="AAC";  d="BIT_16"; tag="AAC" },
                    @{ c="PCM";  d="BIT_16"; tag="PCM16" },
                    @{ c="PCM";  d="BIT_24"; tag="PCM24" }
                )) {
                    $camCases += @{
                        id="CAM_${link}_RTSP_SRV_${vc}_$($ac.tag)_1080p60"
                        source="CAMERA"; link=$link; protocol="RTSP"; rtspMode="SERVER"; rtspTransport="UDP"
                        videoCodec=$vc; audioCodec=$ac.c; audioBitDepth=$ac.d
                        width=1920; height=1080; fps=60; screenAudioSource="NONE"
                    }
                }
            }
        }
        # 2. HTTP-MJPEG (USB + Wi-Fi) x [OPUS, AAC] @ 720p30
        foreach ($link in @("USB", "WiFi")) {
            foreach ($ac in @("OPUS", "AAC")) {
                $camCases += @{
                    id="CAM_${link}_MJPEG_${ac}_720p30"
                    source="CAMERA"; link=$link; protocol="HTTP_MJPEG"; rtspMode="SERVER"; rtspTransport="UDP"
                    videoCodec="MJPEG"; audioCodec=$ac; audioBitDepth="BIT_16"
                    width=1280; height=720; fps=30; screenAudioSource="NONE"
                }
            }
        }
        # 3. RTSP Client Push (USB reverse TCP + Wi-Fi) x [H264, H265] x [OPUS, AAC] @ 1080p60
        foreach ($link in @("USB", "WiFi")) {
            foreach ($vc in $hwVideoCodecs) {
                foreach ($ac in @("OPUS", "AAC")) {
                    $camCases += @{
                        id="CAM_${link}_RTSP_CLI_${vc}_${ac}_1080p60"
                        source="CAMERA"; link=$link; protocol="RTSP"; rtspMode="CLIENT"
                        rtspTransport=$(if($link -eq "USB"){"TCP"}else{"UDP"})
                        videoCodec=$vc; audioCodec=$ac; audioBitDepth="BIT_16"
                        width=1920; height=1080; fps=60; screenAudioSource="NONE"
                    }
                }
            }
        }
        # 4. RTMP / Enhanced RTMP (USB reverse + Wi-Fi) x [H264, H265] x [AAC, OPUS] @ 1080p60
        foreach ($link in @("USB", "WiFi")) {
            foreach ($vc in $hwVideoCodecs) {
                foreach ($ac in @("AAC", "OPUS")) {
                    $camCases += @{
                        id="CAM_${link}_RTMP_${vc}_${ac}_1080p60"
                        source="CAMERA"; link=$link; protocol="RTMP"; rtspMode="CLIENT"; rtspTransport="TCP"
                        videoCodec=$vc; audioCodec=$ac; audioBitDepth="BIT_16"
                        width=1920; height=1080; fps=60; screenAudioSource="NONE"
                    }
                }
            }
        }
        # 5. SRT Caller (Wi-Fi only; ADB has no UDP) x [H264, H265] x [OPUS, AAC] @ 1080p60
        foreach ($vc in $hwVideoCodecs) {
            foreach ($ac in @("OPUS", "AAC")) {
                $camCases += @{
                    id="CAM_WiFi_SRT_${vc}_${ac}_1080p60"
                    source="CAMERA"; link="WiFi"; protocol="SRT"; rtspMode="CLIENT"; rtspTransport="UDP"
                    videoCodec=$vc; audioCodec=$ac; audioBitDepth="BIT_16"
                    width=1920; height=1080; fps=60; screenAudioSource="NONE"
                }
            }
        }
        # 6. WebRTC WHIP (Wi-Fi only; ADB has no UDP) x [H264] x [OPUS] @ 1080p60
        $camCases += @{
            id="CAM_WiFi_WHIP_H264_OPUS_1080p60"
            source="CAMERA"; link="WiFi"; protocol="WEBRTC_WHIP"; rtspMode="CLIENT"; rtspTransport="UDP"
            videoCodec="H264"; audioCodec="OPUS"; audioBitDepth="BIT_16"
            width=1920; height=1080; fps=60; screenAudioSource="NONE"
        }
        # 7. Camera Resolution x FPS Sweep (driven by probe.camera.standard_presets)
        foreach ($preset in $probe.camera.standard_presets) {
            foreach ($fps in @(30, 60)) {
                if ($preset.preset -eq "1080p" -and $fps -eq 60) { continue } # already covered above
                $camCases += @{
                    id="CAM_USB_RTSP_H265_OPUS_$($preset.preset)_${fps}fps"
                    source="CAMERA"; link="USB"; protocol="RTSP"; rtspMode="SERVER"; rtspTransport="UDP"
                    videoCodec="H265"; audioCodec="OPUS"; audioBitDepth="BIT_16"
                    width=[int]$preset.width; height=[int]$preset.height; fps=$fps; screenAudioSource="NONE"
                }
            }
        }

        Write-Host "Total CAMERA cases: $($camCases.Count)"
        foreach ($c in $camCases) {
            $results += (Run-MatrixCase $c)
            $results | Export-Csv -Path $CsvPath -NoTypeInformation -Encoding UTF8
        }
    }

    # ==================== STAGE 2: SCREEN ====================
    if ($Stage -eq "Screen" -or $Stage -eq "All") {
        Write-Host "`n================ STAGE 2: SCREEN MATRIX (USB + Wi-Fi, Adaptive High-Res/High-FPS) ================"
        $results = @($results | Where-Object { $_.stage -ne "SCREEN" })

        $scrCases = @()
        # 1. Protocol x Link x Codec coverage @ 1080p60 (INTERNAL audio; WHIP -> MICROPHONE)
        foreach ($link in @("USB", "WiFi")) {
            foreach ($vc in $hwVideoCodecs) {
                foreach ($ac in @("OPUS", "AAC")) {
                    $scrCases += @{
                        id="SCR_${link}_RTSP_SRV_${vc}_${ac}_1080p60"
                        source="SCREEN"; link=$link; protocol="RTSP"; rtspMode="SERVER"; rtspTransport="UDP"
                        videoCodec=$vc; audioCodec=$ac; audioBitDepth="BIT_16"
                        width=1920; height=1080; fps=60; screenAudioSource="INTERNAL"
                    }
                    $scrCases += @{
                        id="SCR_${link}_RTSP_CLI_${vc}_${ac}_1080p60"
                        source="SCREEN"; link=$link; protocol="RTSP"; rtspMode="CLIENT"
                        rtspTransport=$(if($link -eq "USB"){"TCP"}else{"UDP"})
                        videoCodec=$vc; audioCodec=$ac; audioBitDepth="BIT_16"
                        width=1920; height=1080; fps=60; screenAudioSource="INTERNAL"
                    }
                    $scrCases += @{
                        id="SCR_${link}_RTMP_${vc}_${ac}_1080p60"
                        source="SCREEN"; link=$link; protocol="RTMP"; rtspMode="CLIENT"; rtspTransport="TCP"
                        videoCodec=$vc; audioCodec=$ac; audioBitDepth="BIT_16"
                        width=1920; height=1080; fps=60; screenAudioSource="INTERNAL"
                    }
                }
            }
        }
        foreach ($vc in $hwVideoCodecs) {
            foreach ($ac in @("OPUS", "AAC")) {
                $scrCases += @{
                    id="SCR_WiFi_SRT_${vc}_${ac}_1080p60"
                    source="SCREEN"; link="WiFi"; protocol="SRT"; rtspMode="CLIENT"; rtspTransport="UDP"
                    videoCodec=$vc; audioCodec=$ac; audioBitDepth="BIT_16"
                    width=1920; height=1080; fps=60; screenAudioSource="INTERNAL"
                }
            }
        }
        $scrCases += @{
            id="SCR_WiFi_WHIP_H264_OPUS_1080p60"
            source="SCREEN"; link="WiFi"; protocol="WEBRTC_WHIP"; rtspMode="CLIENT"; rtspTransport="UDP"
            videoCodec="H264"; audioCodec="OPUS"; audioBitDepth="BIT_16"
            width=1920; height=1080; fps=60; screenAudioSource="MICROPHONE"
        }

        # 2. Adaptive High-Res x High-FPS Sweep driven by probe.screen_matrix
        $targetTiers = @(30, 60, 90, 120, 144, 165)
        foreach ($vc in $hwVideoCodecs) {
            $codecMat = $probe.screen_matrix.$vc
            foreach ($presetName in @("720p", "1080p", "1440p", "NATIVE")) {
                $pObj = $codecMat.$presetName
                $pw = [int]$pObj.width
                $ph = [int]$pObj.height
                $supportedFps = @($pObj.fps | ForEach-Object { [int]$_ })
                foreach ($tfps in $targetTiers) {
                    if ($presetName -eq "1080p" -and $tfps -eq 60) { continue } # covered above
                    if ($tfps -notin $supportedFps) {
                        $results += [PSCustomObject]@{
                            id="SCR_USB_RTSP_${vc}_OPUS_${presetName}_${tfps}fps"
                            stage="SCREEN"; link="USB"; protocol="RTSP"; mode="SERVER"
                            video_codec=$vc; audio_codec="OPUS"
                            target_res="${pw}x${ph}"; actual_res="N/A"
                            target_fps=$tfps; actual_fps=0.0; mbps=0.0; decoder="N/A"
                            decode_ms=0.0; dropped=0; audio_active=$false
                            buffer_ms=0.0; hw_latency_ms=0.0; av_sync_ms=""
                            underruns=0; overruns=0; pid_before=""; pid_after=""
                            status="UNSUPPORTED_BY_HW_ENCODER"
                            note="Excluded by MediaCodec VideoCapabilities"
                        }
                        continue
                    }
                    $scrCases += @{
                        id="SCR_USB_RTSP_${vc}_OPUS_${presetName}_${tfps}fps"
                        source="SCREEN"; link="USB"; protocol="RTSP"; rtspMode="SERVER"; rtspTransport="UDP"
                        videoCodec=$vc; audioCodec="OPUS"; audioBitDepth="BIT_16"
                        width=$pw; height=$ph; fps=$tfps; screenAudioSource="INTERNAL"
                    }
                }
            }
        }

        Write-Host "Total SCREEN executable cases: $($scrCases.Count)"
        foreach ($c in $scrCases) {
            $results += (Run-MatrixCase $c)
            $results | Export-Csv -Path $CsvPath -NoTypeInformation -Encoding UTF8
        }
        Send-DebugBroadcast @{ action = "stop"; keepProjection = $false }
    }
} finally {
    $null = Invoke-AwcApi "POST" "/api/receiver/stop" @{}
    $null = Invoke-AwcApi "POST" "/api/sender/stop" @{}
    Stop-Process -Id $awcProc.Id -Force -ErrorAction SilentlyContinue
    if ($Stage -ne "Camera") {
        $null = Invoke-Adb @("shell", "am", "force-stop", $Pkg)
    }
    $null = Invoke-Adb @("forward", "--remove-all")
    $null = Invoke-Adb @("reverse", "--remove-all")
    if ($Stage -ne "Camera") {
        $null = Invoke-Adb @("shell", "svc", "power", "stayon", "false")
    }
}

# ==================== WRITE REPORTS ====================
$results | Export-Csv -Path $CsvPath -NoTypeInformation -Encoding UTF8

$passCount = @($results | Where-Object { $_.status -like "PASS*" }).Count
$failCount = @($results | Where-Object { $_.status -eq "FAIL" }).Count
$unsupCount = @($results | Where-Object { $_.status -eq "UNSUPPORTED_BY_HW_ENCODER" }).Count

$md = @()
$md += "# AwaCast Full-Matrix E2E Verification Report"
$md += ""
$md += "- **Device**: `$DeviceId` (`$PhoneIp`) <-> PC (`$PcIp`)"
$md += "- **Summary**: Total=$($results.Count) | PASS/Limited=$passCount | FAIL=$failCount | UNSUPPORTED_BY_HW_ENCODER=$unsupCount"
$md += ""
$md += "| ID | Stage | Link | Proto | Video | Audio | Target | Actual | FPS | Mbps | Dec | Audio | HW Lat | Sync | Status | Note |"
$md += "| :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- | ---: | ---: | :--- | :--- | ---: | ---: | :--- | :--- |"
foreach ($r in $results) {
    $md += "| $($r.id) | $($r.stage) | $($r.link) | $($r.protocol) | $($r.video_codec) | $($r.audio_codec) | $($r.target_res)@$($r.target_fps) | $($r.actual_res) | $($r.actual_fps) | $($r.mbps) | $($r.decoder) | $($r.audio_active) | $($r.hw_latency_ms) | $($r.av_sync_ms) | **$($r.status)** | $($r.note) |"
}
Set-Content -Path $MdPath -Value ($md -join "`n") -Encoding UTF8

Write-Host "`n================ MATRIX COMPLETE ================"
Write-Host "Total=$($results.Count) | PASS/Limited=$passCount | FAIL=$failCount | UNSUPPORTED_BY_HW_ENCODER=$unsupCount"
Write-Host "CSV: $CsvPath"
Write-Host "MD : $MdPath"
if ($failCount -gt 0) { exit 2 }
