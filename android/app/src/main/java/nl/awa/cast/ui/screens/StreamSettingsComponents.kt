package nl.awa.cast.ui.screens

import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.animateContentSize
import androidx.compose.animation.core.tween
import androidx.compose.animation.expandVertically
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.shrinkVertically
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.input.TextFieldLineLimits
import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.foundation.text.input.setTextAndPlaceCursorAtEnd
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Slider as M3Slider
import androidx.compose.material3.Text as M3Text
import androidx.compose.material3.TextButton as M3TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.unit.dp
import kotlin.math.roundToInt
import nl.awa.cast.stream.RtspMode
import nl.awa.cast.stream.RtspTransport
import nl.awa.cast.stream.SRT_LATENCY_OPTIONS_MS
import nl.awa.cast.stream.SrtMode
import nl.awa.cast.stream.StreamConfig
import nl.awa.cast.stream.StreamProtocol
import nl.awa.cast.ui.components.AwaIcons
import nl.awa.cast.ui.theme.LocalAppStrings
import nl.awa.cast.viewModel.CameraViewModel
import kotlinx.coroutines.flow.distinctUntilChanged
import top.yukonga.miuix.kmp.basic.BasicComponent
import top.yukonga.miuix.kmp.basic.ButtonDefaults
import top.yukonga.miuix.kmp.basic.Slider as MiuixSlider
import top.yukonga.miuix.kmp.basic.Text as MiuixText
import top.yukonga.miuix.kmp.basic.TextButton as MiuixTextButton
import top.yukonga.miuix.kmp.basic.TextField as MiuixTextField
import top.yukonga.miuix.kmp.overlay.OverlayDialog
import top.yukonga.miuix.kmp.preference.ArrowPreference
import top.yukonga.miuix.kmp.theme.MiuixTheme

@Composable
internal fun StreamLockedBanner(
    visible: Boolean,
    isMiuix: Boolean,
    onStopStream: () -> Unit,
) {
    val strings = LocalAppStrings.current
    AnimatedVisibility(
        visible = visible,
        enter = expandVertically() + fadeIn(),
        exit = shrinkVertically() + fadeOut()
    ) {
        PageGroupCard(isMiuix) {
            ExpressiveRowContainer(isMiuix = isMiuix, position = ItemPosition.SINGLE) {
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .padding(horizontal = 16.dp, vertical = 14.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(12.dp)
                ) {
                    Column(modifier = Modifier.weight(1f)) {
                        if (isMiuix) {
                            MiuixText(
                                text = strings.streamLockedTitle,
                                style = MiuixTheme.textStyles.headline2,
                                fontWeight = FontWeight.SemiBold,
                                color = MiuixTheme.colorScheme.primary
                            )
                            Spacer(Modifier.height(2.dp))
                            MiuixText(
                                text = strings.streamLockedSub,
                                style = MiuixTheme.textStyles.body2,
                                color = MiuixTheme.colorScheme.onSurfaceVariantSummary
                            )
                        } else {
                            M3Text(
                                text = strings.streamLockedTitle,
                                style = MaterialTheme.typography.titleSmall,
                                fontWeight = FontWeight.SemiBold,
                                color = MaterialTheme.colorScheme.primary
                            )
                            M3Text(
                                text = strings.streamLockedSub,
                                style = MaterialTheme.typography.bodySmall,
                                color = MaterialTheme.colorScheme.onSurfaceVariant
                            )
                        }
                    }
                    if (isMiuix) {
                        MiuixTextButton(
                            text = strings.stopStreamAction,
                            onClick = onStopStream,
                            colors = ButtonDefaults.textButtonColorsPrimary()
                        )
                    } else {
                        FilledTonalButton(onClick = onStopStream) {
                            M3Text(strings.stopStreamAction)
                        }
                    }
                }
            }
        }
    }
}

@Composable
internal fun ProtocolAdvancedCard(
    streamConfig: StreamConfig,
    localIp: String,
    isStreamLocked: Boolean,
    isMiuix: Boolean,
    camView: CameraViewModel,
) {
    val strings = LocalAppStrings.current
    val enabled = !isStreamLocked

    PageGroupCard(isMiuix) {
        AnimatedContent(
            targetState = streamConfig.protocol,
            transitionSpec = {
                (fadeIn(tween(220)) + expandVertically(tween(260))) togetherWith
                    (fadeOut(tween(150)) + shrinkVertically(tween(200)))
            },
            label = "protocolAdvancedPanel",
            modifier = Modifier.animateContentSize()
        ) { activeProtocol ->
            Column {
                when (activeProtocol) {
                    StreamProtocol.RTSP -> {
                        val modeOptions = remember(strings) { listOf(strings.rtspModeServer, strings.rtspModeClient) }
                        val modeIdx = if (streamConfig.rtspMode == RtspMode.SERVER) 0 else 1
                        PageDropdownRow(
                            title = strings.rtspModeTitle,
                            options = modeOptions,
                            selectedIndex = modeIdx,
                            onSelect = { camView.setRtspMode(if (it == 0) RtspMode.SERVER else RtspMode.CLIENT) },
                            isMiuix = isMiuix,
                            enabled = enabled,
                            icon = AwaIcons.Tune,
                            position = ItemPosition.TOP
                        )

                        val transportOptions = remember { listOf("UDP (默认)", "TCP") }
                        val transportIdx = if (streamConfig.rtspTransport == RtspTransport.UDP) 0 else 1
                        PageDropdownRow(
                            title = strings.rtspTransportTitle,
                            options = transportOptions,
                            selectedIndex = transportIdx,
                            onSelect = { camView.setRtspTransport(if (it == 0) RtspTransport.UDP else RtspTransport.TCP) },
                            isMiuix = isMiuix,
                            enabled = enabled,
                            icon = AwaIcons.Wifi,
                            position = ItemPosition.MIDDLE
                        )

                        AnimatedContent(
                            targetState = streamConfig.rtspMode,
                            transitionSpec = {
                                (fadeIn(tween(200)) + expandVertically(tween(220))) togetherWith
                                    (fadeOut(tween(140)) + shrinkVertically(tween(180)))
                            },
                            label = "rtspModeFields"
                        ) { mode ->
                            Column {
                                if (mode == RtspMode.SERVER) {
                                    PageReadOnlyRow(
                                        title = strings.localEndpointTitle,
                                        value = streamConfig.serverEndpointPreview(localIp) ?: "rtsp://$localIp:${streamConfig.rtspPort}/",
                                        isMiuix = isMiuix,
                                        monospace = true,
                                        position = ItemPosition.MIDDLE
                                    )
                                    PageEditableValueRow(
                                        title = strings.rtspPortTitle,
                                        value = streamConfig.rtspPort.toString(),
                                        placeholder = "8554",
                                        isMiuix = isMiuix,
                                        enabled = enabled,
                                        numericOnly = true,
                                        onSave = { raw -> raw.toIntOrNull()?.let(camView::setRtspPort) },
                                        position = ItemPosition.MIDDLE
                                    )
                                } else {
                                    PageInlineTextFieldRow(
                                        label = strings.targetPushUrlTitle,
                                        placeholder = "rtsp://192.168.1.100:8554/live/cam",
                                        value = streamConfig.rtspPushUrl,
                                        onValueChange = camView::setRtspPushUrl,
                                        isMiuix = isMiuix,
                                        enabled = enabled,
                                        position = ItemPosition.MIDDLE
                                    )
                                }
                            }
                        }

                        PageEditableValueRow(
                            title = strings.rtspUsernameTitle,
                            value = streamConfig.rtspUsername,
                            emptyDisplay = strings.optionalUnset,
                            placeholder = "admin",
                            isMiuix = isMiuix,
                            enabled = enabled,
                            onSave = { camView.setRtspAuth(it, streamConfig.rtspPassword) },
                            position = ItemPosition.MIDDLE
                        )
                        PageEditableValueRow(
                            title = strings.rtspPasswordTitle,
                            value = streamConfig.rtspPassword,
                            emptyDisplay = strings.optionalUnset,
                            placeholder = "••••••",
                            isMiuix = isMiuix,
                            enabled = enabled,
                            isSecret = true,
                            onSave = { camView.setRtspAuth(streamConfig.rtspUsername, it) },
                            position = ItemPosition.MIDDLE
                        )
                        val isZhLabel = strings.rtspUsernameTitle.any { it.code > 127 }
                        PageToggleRow(
                            title = if (isZhLabel) "仅本机/USB 控制监听 (127.0.0.1)" else "USB/Loopback-only Control (127.0.0.1)",
                            summary = if (isZhLabel) "仅允许 USB adb 隧道访问 :8080 控制接口，屏蔽局域网" else "Restrict :8080 control/MJPEG to USB adb tunnel only",
                            checked = streamConfig.controlBindLoopbackOnly,
                            onCheckedChange = camView::setControlBindLoopbackOnly,
                            isMiuix = isMiuix,
                            enabled = enabled,
                            icon = AwaIcons.Tune,
                            position = ItemPosition.BOTTOM
                        )
                    }

                    StreamProtocol.SRT -> {
                        val modeOptions = remember(strings) { listOf(strings.srtModeListener, strings.srtModeCaller) }
                        val modeIdx = if (streamConfig.srtMode == SrtMode.LISTENER) 0 else 1
                        PageDropdownRow(
                            title = strings.srtModeTitle,
                            options = modeOptions,
                            selectedIndex = modeIdx,
                            onSelect = { if (it == 1) camView.setSrtMode(SrtMode.CALLER) },
                            isMiuix = isMiuix,
                            enabled = enabled,
                            disabledIndices = setOf(0),
                            icon = AwaIcons.Tune,
                            position = ItemPosition.TOP
                        )

                        val latencyLabels = remember { SRT_LATENCY_OPTIONS_MS.map { "$it ms" } }
                        val latencyIdx = SRT_LATENCY_OPTIONS_MS.indexOf(streamConfig.srtLatencyMs).coerceAtLeast(0)
                        PageDropdownRow(
                            title = strings.srtLatencyTitle,
                            options = latencyLabels,
                            selectedIndex = latencyIdx,
                            onSelect = { camView.setSrtLatencyMs(SRT_LATENCY_OPTIONS_MS[it]) },
                            isMiuix = isMiuix,
                            enabled = enabled,
                            icon = AwaIcons.Speed,
                            position = ItemPosition.MIDDLE
                        )

                        if (streamConfig.srtMode == SrtMode.LISTENER) {
                            PageReadOnlyRow(
                                title = strings.localEndpointTitle,
                                value = streamConfig.serverEndpointPreview(localIp) ?: "srt://$localIp:${streamConfig.srtPort}",
                                isMiuix = isMiuix,
                                monospace = true,
                                position = ItemPosition.MIDDLE
                            )
                            PageEditableValueRow(
                                title = strings.srtPortTitle,
                                value = streamConfig.srtPort.toString(),
                                placeholder = "9000",
                                isMiuix = isMiuix,
                                enabled = enabled,
                                numericOnly = true,
                                onSave = { raw -> raw.toIntOrNull()?.let(camView::setSrtPort) },
                                position = ItemPosition.MIDDLE
                            )
                        } else {
                            PageInlineTextFieldRow(
                                label = strings.targetPushUrlTitle,
                                placeholder = "srt://192.168.1.100:9000",
                                value = streamConfig.srtPushUrl,
                                onValueChange = camView::setSrtPushUrl,
                                isMiuix = isMiuix,
                                enabled = enabled,
                                position = ItemPosition.MIDDLE
                            )
                        }

                        PageEditableValueRow(
                            title = strings.srtStreamIdTitle,
                            value = streamConfig.srtStreamId,
                            emptyDisplay = strings.optionalUnset,
                            placeholder = "#!::r=live/cam,m=publish",
                            isMiuix = isMiuix,
                            enabled = enabled,
                            onSave = camView::setSrtStreamId,
                            position = ItemPosition.MIDDLE
                        )
                        PageEditableValueRow(
                            title = strings.srtPassphraseTitle,
                            value = streamConfig.srtPassphrase,
                            emptyDisplay = strings.optionalUnset,
                            placeholder = "10~79 chars",
                            isMiuix = isMiuix,
                            enabled = enabled,
                            isSecret = true,
                            onSave = camView::setSrtPassphrase,
                            position = ItemPosition.BOTTOM
                        )
                    }

                    StreamProtocol.RTMP -> {
                        PageInlineTextFieldRow(
                            label = strings.targetPushUrlTitle,
                            placeholder = "rtmp://192.168.1.100:1935/live/cam",
                            value = streamConfig.rtmpUrl,
                            onValueChange = camView::setRtmpUrl,
                            isMiuix = isMiuix,
                            enabled = enabled,
                            position = ItemPosition.TOP
                        )
                        PageToggleRow(
                            title = strings.enhancedRtmpTitle,
                            summary = strings.enhancedRtmpSub,
                            checked = streamConfig.enhancedRtmp,
                            onCheckedChange = camView::setEnhancedRtmp,
                            isMiuix = isMiuix,
                            enabled = enabled,
                            icon = AwaIcons.Speed,
                            position = ItemPosition.BOTTOM
                        )
                    }

                    StreamProtocol.WEBRTC_WHIP -> {
                        PageInlineTextFieldRow(
                            label = strings.whipUrlTitle,
                            placeholder = "http://192.168.1.100:8889/cam/whip",
                            value = streamConfig.whipUrl,
                            onValueChange = camView::setWhipUrl,
                            isMiuix = isMiuix,
                            enabled = enabled,
                            position = ItemPosition.TOP
                        )
                        PageEditableValueRow(
                            title = strings.whipTokenTitle,
                            value = streamConfig.whipBearerToken,
                            emptyDisplay = strings.optionalUnset,
                            placeholder = "Bearer token",
                            isMiuix = isMiuix,
                            enabled = enabled,
                            isSecret = true,
                            onSave = camView::setWhipBearerToken,
                            position = ItemPosition.MIDDLE
                        )
                        PageEditableValueRow(
                            title = strings.whipIceTitle,
                            value = streamConfig.whipIceServer,
                            emptyDisplay = strings.whipIceEmptySub,
                            placeholder = "stun:stun.l.google.com:19302",
                            isMiuix = isMiuix,
                            enabled = enabled,
                            onSave = camView::setWhipIceServer,
                            position = ItemPosition.BOTTOM
                        )
                    }

                    StreamProtocol.HTTP_MJPEG -> {
                        var sliderPosition by remember(streamConfig.jpegQuality) {
                            mutableFloatStateOf(streamConfig.jpegQuality.toFloat())
                        }
                        PageReadOnlyRow(
                            title = strings.localEndpointTitle,
                            value = streamConfig.serverEndpointPreview(localIp) ?: "http://$localIp:${streamConfig.httpPort}/video",
                            isMiuix = isMiuix,
                            monospace = true,
                            position = ItemPosition.TOP
                        )
                        PageEditableValueRow(
                            title = strings.httpPortTitle,
                            value = streamConfig.httpPort.toString(),
                            placeholder = "8080",
                            isMiuix = isMiuix,
                            enabled = enabled,
                            numericOnly = true,
                            onSave = { raw -> raw.toIntOrNull()?.let(camView::setHttpPort) },
                            position = ItemPosition.MIDDLE
                        )
                        ExpressiveRowContainer(isMiuix = isMiuix, position = ItemPosition.MIDDLE) {
                            Column(modifier = Modifier.padding(horizontal = 16.dp, vertical = 12.dp)) {
                                val label = "${strings.jpegQuality}: ${sliderPosition.toInt()}%"
                                if (isMiuix) {
                                    MiuixText(label, style = MiuixTheme.textStyles.body2, fontWeight = FontWeight.Medium)
                                    Spacer(Modifier.height(6.dp))
                                    MiuixSlider(
                                        value = sliderPosition,
                                        onValueChange = { sliderPosition = it },
                                        onValueChangeFinished = { camView.setQuality(sliderPosition.toInt()) },
                                        valueRange = 10f..100f,
                                        modifier = Modifier.fillMaxWidth()
                                    )
                                } else {
                                    M3Text(label, style = MaterialTheme.typography.bodyMedium, fontWeight = FontWeight.Medium)
                                    M3Slider(
                                        value = sliderPosition,
                                        onValueChange = { sliderPosition = it },
                                        onValueChangeFinished = { camView.setQuality(sliderPosition.toInt()) },
                                        valueRange = 10f..100f,
                                        modifier = Modifier.fillMaxWidth()
                                    )
                                }
                            }
                        }
                        PageToggleRow(
                            title = strings.mjpegStandaloneAudioTitle,
                            summary = strings.mjpegStandaloneAudioSub,
                            checked = streamConfig.mjpegStandaloneRtspAudio,
                            onCheckedChange = camView::setMjpegStandaloneRtspAudio,
                            isMiuix = isMiuix,
                            enabled = enabled,
                            icon = AwaIcons.Mic,
                            position = ItemPosition.BOTTOM
                        )
                    }
                }
            }
        }
    }
}

/** Discrete stepped slider row for Audio Bitrate (32k..320k for Opus; 64k..320k for AAC). */
@Composable
internal fun PageSteppedBitrateSliderRow(
    title: String,
    bitratesBps: List<Int>,
    selectedBps: Int,
    onSelectBps: (Int) -> Unit,
    isMiuix: Boolean,
    enabled: Boolean = true,
    position: ItemPosition = ItemPosition.BOTTOM,
) {
    if (bitratesBps.isEmpty()) return
    val currentIdx = bitratesBps.indexOf(selectedBps).coerceIn(0, bitratesBps.lastIndex)
    var sliderIdx by remember(bitratesBps, currentIdx) { mutableFloatStateOf(currentIdx.toFloat()) }
    val activeIdx = sliderIdx.roundToInt().coerceIn(0, bitratesBps.lastIndex)
    val activeKbps = bitratesBps[activeIdx] / 1000
    val maxIdx = (bitratesBps.size - 1).coerceAtLeast(1).toFloat()

    ExpressiveRowContainer(isMiuix = isMiuix, position = position) {
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .alpha(if (enabled) 1f else 0.52f)
                .padding(horizontal = 16.dp, vertical = 14.dp),
            verticalArrangement = Arrangement.spacedBy(6.dp)
        ) {
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.SpaceBetween,
                verticalAlignment = Alignment.CenterVertically
            ) {
                if (isMiuix) {
                    MiuixText(
                        text = title,
                        style = MiuixTheme.textStyles.headline2,
                        fontWeight = FontWeight.Medium
                    )
                    MiuixText(
                        text = "$activeKbps kbps",
                        style = MiuixTheme.textStyles.body2,
                        color = MiuixTheme.colorScheme.primary,
                        fontWeight = FontWeight.SemiBold,
                        fontFamily = FontFamily.Monospace
                    )
                } else {
                    M3Text(
                        text = title,
                        style = MaterialTheme.typography.bodyLarge,
                        fontWeight = FontWeight.Medium
                    )
                    M3Text(
                        text = "$activeKbps kbps",
                        style = MaterialTheme.typography.labelLarge,
                        color = MaterialTheme.colorScheme.primary,
                        fontFamily = FontFamily.Monospace
                    )
                }
            }

            if (isMiuix) {
                MiuixSlider(
                    value = sliderIdx,
                    onValueChange = { raw ->
                        if (enabled) {
                            val snapped = raw.roundToInt().coerceIn(0, bitratesBps.lastIndex)
                            sliderIdx = snapped.toFloat()
                        }
                    },
                    onValueChangeFinished = {
                        if (enabled) {
                            val snapped = sliderIdx.roundToInt().coerceIn(0, bitratesBps.lastIndex)
                            onSelectBps(bitratesBps[snapped])
                        }
                    },
                    valueRange = 0f..maxIdx,
                    enabled = enabled,
                    modifier = Modifier.fillMaxWidth()
                )
            } else {
                M3Slider(
                    value = sliderIdx,
                    onValueChange = { raw ->
                        if (enabled) {
                            val snapped = raw.roundToInt().coerceIn(0, bitratesBps.lastIndex)
                            sliderIdx = snapped.toFloat()
                        }
                    },
                    onValueChangeFinished = {
                        if (enabled) {
                            val snapped = sliderIdx.roundToInt().coerceIn(0, bitratesBps.lastIndex)
                            onSelectBps(bitratesBps[snapped])
                        }
                    },
                    valueRange = 0f..maxIdx,
                    steps = (bitratesBps.size - 2).coerceAtLeast(0),
                    enabled = enabled,
                    modifier = Modifier.fillMaxWidth()
                )
            }

            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.SpaceBetween
            ) {
                bitratesBps.forEachIndexed { idx, bps ->
                    val isSelected = idx == activeIdx
                    val label = "${bps / 1000}k"
                    if (isMiuix) {
                        MiuixText(
                            text = label,
                            style = MiuixTheme.textStyles.footnote1,
                            fontWeight = if (isSelected) FontWeight.SemiBold else FontWeight.Normal,
                            color = if (isSelected) MiuixTheme.colorScheme.primary
                            else MiuixTheme.colorScheme.onSurfaceVariantSummary
                        )
                    } else {
                        M3Text(
                            text = label,
                            style = MaterialTheme.typography.labelSmall,
                            fontWeight = if (isSelected) FontWeight.SemiBold else FontWeight.Normal,
                            color = if (isSelected) MaterialTheme.colorScheme.primary
                            else MaterialTheme.colorScheme.onSurfaceVariant
                        )
                    }
                }
            }
        }
    }
}

/** Dual-engine dialog for custom video bitrate input (kbps). */
@Composable
internal fun CustomBitrateDialog(
    show: Boolean,
    currentKbps: Int,
    isMiuix: Boolean,
    onDismiss: () -> Unit,
    onSaveKbps: (Int) -> Unit,
) {
    val strings = LocalAppStrings.current
    val initialText = if (currentKbps > 0) currentKbps.toString() else "8000"

    if (isMiuix) {
        val inputState = rememberTextFieldState(initialText = initialText)
        LaunchedEffect(show) {
            if (show) inputState.setTextAndPlaceCursorAtEnd(initialText)
        }
        OverlayDialog(
            show = show,
            title = strings.videoBitrateCustomDialogTitle,
            summary = strings.videoBitrateCustomHint,
            onDismissRequest = onDismiss
        ) {
            Column(verticalArrangement = Arrangement.spacedBy(16.dp)) {
                MiuixTextField(
                    state = inputState,
                    label = "kbps (500 ~ 100000)",
                    useLabelAsPlaceholder = true,
                    lineLimits = TextFieldLineLimits.SingleLine,
                    keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number),
                    modifier = Modifier.fillMaxWidth()
                )
                Row(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                    MiuixTextButton(
                        text = strings.dialogCancel,
                        onClick = onDismiss,
                        modifier = Modifier.weight(1f)
                    )
                    MiuixTextButton(
                        text = strings.dialogSave,
                        onClick = {
                            val parsed = inputState.text.toString().filter { it.isDigit() }.toIntOrNull()
                            if (parsed != null && parsed in 500..100_000) {
                                onSaveKbps(parsed)
                                onDismiss()
                            }
                        },
                        colors = ButtonDefaults.textButtonColorsPrimary(),
                        modifier = Modifier.weight(1f)
                    )
                }
            }
        }
    } else if (show) {
        var draft by remember(currentKbps) { mutableStateOf(initialText) }
        val parsed = draft.toIntOrNull()
        val isValid = parsed != null && parsed in 500..100_000
        AlertDialog(
            onDismissRequest = onDismiss,
            title = { M3Text(strings.videoBitrateCustomDialogTitle) },
            text = {
                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    M3Text(
                        text = strings.videoBitrateCustomHint,
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant
                    )
                    OutlinedTextField(
                        value = draft,
                        onValueChange = { next -> draft = next.filter { it.isDigit() }.take(6) },
                        singleLine = true,
                        isError = draft.isNotEmpty() && !isValid,
                        placeholder = { M3Text("8000") },
                        suffix = { M3Text("kbps") },
                        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number),
                        modifier = Modifier.fillMaxWidth()
                    )
                }
            },
            confirmButton = {
                M3TextButton(
                    enabled = isValid,
                    onClick = {
                        parsed?.let {
                            onSaveKbps(it)
                            onDismiss()
                        }
                    }
                ) {
                    M3Text(strings.dialogSave)
                }
            },
            dismissButton = {
                M3TextButton(onClick = onDismiss) {
                    M3Text(strings.dialogCancel)
                }
            }
        )
    }
}

@Composable
internal fun PageReadOnlyRow(
    title: String,
    value: String,
    summary: String? = null,
    isMiuix: Boolean,
    monospace: Boolean = false,
    icon: ImageVector? = null,
    position: ItemPosition = ItemPosition.MIDDLE,
) {
    if (isMiuix) {
        BasicComponent(
            title = title,
            summary = summary,
            endActions = {
                MiuixText(
                    text = value,
                    style = MiuixTheme.textStyles.body2,
                    color = MiuixTheme.colorScheme.onSurfaceVariantSummary,
                    fontFamily = if (monospace) FontFamily.Monospace else FontFamily.Default
                )
            }
        )
    } else {
        ExpressiveRowContainer(isMiuix = false, position = position) {
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .padding(horizontal = 16.dp, vertical = 15.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(14.dp)
            ) {
                if (icon != null) {
                    Icon(
                        imageVector = icon,
                        contentDescription = null,
                        tint = MaterialTheme.colorScheme.onSurfaceVariant,
                        modifier = Modifier.size(22.dp)
                    )
                }
                Column(modifier = Modifier.weight(1f)) {
                    M3Text(title, style = MaterialTheme.typography.bodyLarge, fontWeight = FontWeight.Medium)
                    if (summary != null) {
                        M3Text(
                            text = summary,
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant
                        )
                    }
                }
                M3Text(
                    text = value,
                    style = MaterialTheme.typography.bodyMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    fontFamily = if (monospace) FontFamily.Monospace else FontFamily.Default
                )
            }
        }
    }
}

@Composable
internal fun PageInlineTextFieldRow(
    label: String,
    placeholder: String,
    value: String,
    onValueChange: (String) -> Unit,
    isMiuix: Boolean,
    enabled: Boolean = true,
    position: ItemPosition = ItemPosition.MIDDLE,
) {
    ExpressiveRowContainer(isMiuix = isMiuix, position = position) {
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .alpha(if (enabled) 1f else 0.55f)
                .padding(horizontal = 16.dp, vertical = 12.dp),
            verticalArrangement = Arrangement.spacedBy(6.dp)
        ) {
            if (isMiuix) {
                MiuixText(
                    text = label,
                    style = MiuixTheme.textStyles.body2,
                    fontWeight = FontWeight.Medium,
                    color = MiuixTheme.colorScheme.onSurface
                )
                val state = rememberTextFieldState(initialText = value)
                LaunchedEffect(value) {
                    if (state.text.toString() != value) {
                        state.setTextAndPlaceCursorAtEnd(value)
                    }
                }
                LaunchedEffect(state) {
                    snapshotFlow { state.text.toString() }
                        .distinctUntilChanged()
                        .collect { text ->
                            if (enabled && text != value) onValueChange(text)
                        }
                }
                MiuixTextField(
                    state = state,
                    label = placeholder,
                    useLabelAsPlaceholder = true,
                    enabled = enabled,
                    lineLimits = TextFieldLineLimits.SingleLine,
                    modifier = Modifier.fillMaxWidth()
                )
            } else {
                OutlinedTextField(
                    value = value,
                    onValueChange = { if (enabled) onValueChange(it) },
                    enabled = enabled,
                    singleLine = true,
                    label = { M3Text(label) },
                    placeholder = { M3Text(placeholder) },
                    modifier = Modifier.fillMaxWidth()
                )
            }
        }
    }
}

@Composable
internal fun PageEditableValueRow(
    title: String,
    value: String,
    placeholder: String,
    isMiuix: Boolean,
    enabled: Boolean = true,
    emptyDisplay: String? = null,
    numericOnly: Boolean = false,
    isSecret: Boolean = false,
    onSave: (String) -> Unit,
    position: ItemPosition = ItemPosition.MIDDLE,
) {
    val strings = LocalAppStrings.current
    var showDialog by remember { mutableStateOf(false) }

    val displaySummary = when {
        value.isBlank() -> emptyDisplay ?: strings.optionalUnset
        isSecret -> "•••••• (${strings.configuredMasked})"
        else -> value
    }

    if (isMiuix) {
        ArrowPreference(
            title = title,
            summary = displaySummary,
            enabled = enabled,
            onClick = { if (enabled) showDialog = true }
        )
        val inputState = rememberTextFieldState(initialText = value)
        LaunchedEffect(showDialog) {
            if (showDialog) inputState.setTextAndPlaceCursorAtEnd(value)
        }
        OverlayDialog(
            show = showDialog,
            title = title,
            onDismissRequest = { showDialog = false }
        ) {
            Column(verticalArrangement = Arrangement.spacedBy(16.dp)) {
                MiuixTextField(
                    state = inputState,
                    label = placeholder,
                    useLabelAsPlaceholder = true,
                    lineLimits = TextFieldLineLimits.SingleLine,
                    keyboardOptions = KeyboardOptions(
                        keyboardType = when {
                            numericOnly -> KeyboardType.Number
                            isSecret -> KeyboardType.Password
                            else -> KeyboardType.Text
                        }
                    ),
                    modifier = Modifier.fillMaxWidth()
                )
                Row(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                    MiuixTextButton(
                        text = strings.dialogCancel,
                        onClick = { showDialog = false },
                        modifier = Modifier.weight(1f)
                    )
                    MiuixTextButton(
                        text = strings.dialogSave,
                        onClick = {
                            onSave(inputState.text.toString())
                            showDialog = false
                        },
                        colors = ButtonDefaults.textButtonColorsPrimary(),
                        modifier = Modifier.weight(1f)
                    )
                }
            }
        }
    } else {
        PageArrowRow(
            title = title,
            summary = displaySummary,
            onClick = { if (enabled) showDialog = true },
            isMiuix = false,
            enabled = enabled,
            position = position
        )
        if (showDialog) {
            var draft by remember(value) { mutableStateOf(value) }
            AlertDialog(
                onDismissRequest = { showDialog = false },
                title = { M3Text(title) },
                text = {
                    OutlinedTextField(
                        value = draft,
                        onValueChange = { next ->
                            draft = if (numericOnly) next.filter { it.isDigit() } else next
                        },
                        singleLine = true,
                        placeholder = { M3Text(placeholder) },
                        visualTransformation = if (isSecret) PasswordVisualTransformation() else VisualTransformation.None,
                        keyboardOptions = KeyboardOptions(
                            keyboardType = when {
                                numericOnly -> KeyboardType.Number
                                isSecret -> KeyboardType.Password
                                else -> KeyboardType.Text
                            }
                        ),
                        modifier = Modifier.fillMaxWidth()
                    )
                },
                confirmButton = {
                    M3TextButton(onClick = {
                        onSave(draft)
                        showDialog = false
                    }) {
                        M3Text(strings.dialogSave)
                    }
                },
                dismissButton = {
                    M3TextButton(onClick = { showDialog = false }) {
                        M3Text(strings.dialogCancel)
                    }
                }
            )
        }
    }
}
