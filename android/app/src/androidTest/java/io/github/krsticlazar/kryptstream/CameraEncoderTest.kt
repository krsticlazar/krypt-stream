// Runs the real camera and hardware encoder for roughly two seconds on a device.
package io.github.krsticlazar.kryptstream

import android.Manifest
import android.content.Intent
import androidx.test.platform.app.InstrumentationRegistry
import io.github.krsticlazar.kryptstream.net.CaptureOutput
import io.github.krsticlazar.kryptstream.protocol.AvcPicture
import io.github.krsticlazar.kryptstream.protocol.validateAccessUnit
import io.github.krsticlazar.kryptstream.video.CameraEncoderCapture
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicReference

class CameraEncoderTest {
    @Test
    fun cameraEncodesTwoSecondsAndProvidesIdrWithParameterSets() {
        val instrumentation = InstrumentationRegistry.getInstrumentation()
        val context = instrumentation.targetContext
        instrumentation.uiAutomation.grantRuntimePermission(context.packageName, Manifest.permission.CAMERA)
        val activity = instrumentation.startActivitySync(
            Intent(context, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
        ) as MainActivity

        val complete = CountDownLatch(1)
        val failure = AtomicReference<Throwable>()
        var firstUs: Long? = null
        var foundIdr = false
        var size: Pair<Int, Int>? = null
        val output = object : CaptureOutput {
            override fun size(width: Int, height: Int) {
                size = width to height
            }

            override fun picture(picture: AvcPicture, presentationUs: Long) {
                try {
                    if (picture.isIdr) {
                        assertEquals(listOf(7, 8), validateAccessUnit(picture.bytes, true).take(2))
                        foundIdr = true
                    }
                    val start = firstUs ?: presentationUs.also { firstUs = it }
                    if (presentationUs - start >= 2_000_000) complete.countDown()
                } catch (error: AssertionError) {
                    failure.compareAndSet(null, error)
                    complete.countDown()
                } catch (error: IllegalArgumentException) {
                    failed(error)
                }
            }

            override fun dropped() = Unit

            override fun failed(error: Exception) {
                failure.compareAndSet(null, error)
                complete.countDown()
            }
        }

        try {
            CameraEncoderCapture(activity, output).use {
                assertTrue("Timed out waiting for two seconds of encoder output", complete.await(15, TimeUnit.SECONDS))
                assertNull(failure.get())
                assertEquals(1280 to 720, size)
                assertTrue("Encoder produced no IDR with SPS/PPS", foundIdr)
            }
        } finally {
            instrumentation.runOnMainSync { activity.finish() }
        }
    }
}
