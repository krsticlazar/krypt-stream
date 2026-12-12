// Hosts the decoder's SurfaceView and releases its codec before the holder destroys the surface.
package io.github.krsticlazar.kryptstream.video

import android.view.SurfaceHolder
import android.view.SurfaceView
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.viewinterop.AndroidView
import io.github.krsticlazar.kryptstream.net.ScreenTarget

@Composable
internal fun ScreenVideo(target: ScreenTarget, modifier: Modifier) {
    var aspectRatio by remember { mutableFloatStateOf(16f / 9) }
    AndroidView(
        modifier = modifier.aspectRatio(aspectRatio),
        factory = { context ->
            SurfaceView(context).apply {
                holder.addCallback(object : SurfaceHolder.Callback {
                    private var attachment: AutoCloseable? = null

                    override fun surfaceCreated(holder: SurfaceHolder) {
                        val surface = holder.surface
                        attachment = target.attach { config ->
                            AvcSurfaceDecoder(surface, config).also {
                                post { aspectRatio = config.width.toFloat() / config.height }
                            }
                        }
                    }

                    override fun surfaceChanged(holder: SurfaceHolder, format: Int, width: Int, height: Int) = Unit

                    override fun surfaceDestroyed(holder: SurfaceHolder) {
                        attachment?.close()
                        attachment = null
                    }
                })
            }
        },
    )
}
