// Decodes the shared protocol IDR with MediaCodec and verifies it renders on a real SurfaceView.
package io.github.krsticlazar.kryptstream

import android.content.Intent
import android.view.Surface
import android.view.SurfaceHolder
import android.view.SurfaceView
import androidx.test.platform.app.InstrumentationRegistry
import io.github.krsticlazar.kryptstream.net.DecodeEvent
import io.github.krsticlazar.kryptstream.protocol.AvcConfig
import io.github.krsticlazar.kryptstream.video.AvcSurfaceDecoder
import org.junit.Assert.assertTrue
import org.junit.Test
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit

class ScreenDecoderTest {
    @Test
    fun rendersTheProtocolIdr() {
        val instrumentation = InstrumentationRegistry.getInstrumentation()
        val hex = instrumentation.context.assets.open("vectors.tsv").bufferedReader().useLines { lines ->
            lines.first { it.startsWith("access_unit\tidr_frame\t") }.split('\t')[2]
        }
        val idr = hex.chunked(2).map { it.toInt(16).toByte() }.toByteArray()
        val config = AvcConfig.fromIdr(idr)
        val context = instrumentation.targetContext
        val activity = instrumentation.startActivitySync(
            Intent(context, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
        )
        val surfaces = LinkedBlockingQueue<Surface>()
        try {
            instrumentation.runOnMainSync {
                val view = SurfaceView(activity)
                view.holder.addCallback(object : SurfaceHolder.Callback {
                    override fun surfaceCreated(holder: SurfaceHolder) {
                        surfaces.add(holder.surface)
                    }
                    override fun surfaceChanged(holder: SurfaceHolder, format: Int, width: Int, height: Int) = Unit
                    override fun surfaceDestroyed(holder: SurfaceHolder) = Unit
                })
                activity.setContentView(view)
            }
            val surface = checkNotNull(surfaces.poll(5, TimeUnit.SECONDS)) { "SurfaceView did not create a surface" }
            AvcSurfaceDecoder(surface, config).use { decoder ->
                assertTrue(decoder.submit(config.pictureBytes(idr), 1))
                val deadline = System.nanoTime() + TimeUnit.SECONDS.toNanos(5)
                var decoded = false
                var displayed = false
                while (System.nanoTime() - deadline < 0 && !(decoded && displayed)) {
                    for (event in decoder.takeEvents()) {
                        when (event) {
                            DecodeEvent.Decoded(1) -> decoded = true
                            is DecodeEvent.Displayed -> displayed = true
                            DecodeEvent.Failed -> throw AssertionError("MediaCodec reported a decoding failure")
                            else -> Unit
                        }
                    }
                    if (!(decoded && displayed)) Thread.sleep(10)
                }
                assertTrue("The IDR did not produce a decoder output buffer", decoded)
                assertTrue("The IDR was not rendered on the surface", displayed)
            }
        } finally {
            instrumentation.runOnMainSync { activity.finish() }
        }
    }
}
