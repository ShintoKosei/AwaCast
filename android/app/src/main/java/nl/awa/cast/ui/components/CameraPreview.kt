package nl.awa.cast.ui.components

import android.graphics.SurfaceTexture
import android.view.Surface
import android.view.TextureView
import androidx.camera.view.PreviewView
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.viewinterop.AndroidView
import androidx.lifecycle.compose.LocalLifecycleOwner
import nl.awa.cast.viewModel.CameraViewModel

@Composable
fun Preview(
    viewModel: CameraViewModel,
    modifier: Modifier = Modifier
) {
    val streamMode by viewModel.streamMode
    val showLocalPreview by viewModel.showLocalPreview
    val surfaceEpoch by viewModel.previewSurfaceEpoch
    val context = LocalContext.current
    val lifecycleOwner = LocalLifecycleOwner.current

    if (!showLocalPreview) {
        return
    }

    if (streamMode == CameraViewModel.StreamMode.MJPEG) {
        val stretchFix = viewModel.effectiveStretchFix()

        key(surfaceEpoch) {
            AndroidView(
                modifier = modifier.clipToBounds(),
                factory = { ctx ->
                    PreviewView(ctx).apply {
                        // TextureView-backed PreviewView is captured by Compose LayerBackdrop for live blur
                        implementationMode = PreviewView.ImplementationMode.COMPATIBLE
                        scaleType = PreviewView.ScaleType.FILL_CENTER
                        viewModel.attachPreviewSurface(context, lifecycleOwner, this)
                    }
                },
                update = { view ->
                    view.scaleY = maxOf(1f, stretchFix)
                    view.scaleX = maxOf(1f, 1f / stretchFix)
                }
            )
        }
    } else {
        // Recreate TextureView + Surface cleanly whenever surfaceEpoch increments (rotation, resolution, FPS, bitrate)
        // so GlStreamInterface always attaches to a fresh EGL SurfaceTexture producer without freezing.
        key(surfaceEpoch) {
            val activeSurface = remember { mutableStateOf<Surface?>(null) }

            AndroidView(
                modifier = modifier.clipToBounds(),
                factory = { ctx ->
                    TextureView(ctx).apply {
                        isOpaque = true
                        isClickable = false
                        isFocusable = false
                        surfaceTextureListener = object : TextureView.SurfaceTextureListener {
                            override fun onSurfaceTextureAvailable(st: SurfaceTexture, width: Int, height: Int) {
                                val surface = Surface(st)
                                activeSurface.value?.release()
                                activeSurface.value = surface
                                viewModel.attachRtspTextureSurface(this@apply, surface, width, height)
                            }

                            override fun onSurfaceTextureSizeChanged(st: SurfaceTexture, width: Int, height: Int) {
                                viewModel.updateRtspTextureSurfaceSize(width, height)
                            }

                            override fun onSurfaceTextureDestroyed(st: SurfaceTexture): Boolean {
                                val surface = activeSurface.value
                                activeSurface.value = null
                                viewModel.detachRtspTextureSurface(surface)
                                surface?.release()
                                return true
                            }

                            override fun onSurfaceTextureUpdated(st: SurfaceTexture) = Unit
                        }
                    }
                }
            )

            DisposableEffect(Unit) {
                onDispose {
                    val surface = activeSurface.value
                    activeSurface.value = null
                    viewModel.detachRtspTextureSurface(surface)
                    surface?.release()
                }
            }
        }
    }
}
