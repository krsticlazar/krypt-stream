// Keeps the Android sender's frame counter and monotonic clock across stream restarts.
package io.github.krsticlazar.kryptstream.net

import java.io.IOException

internal class FrameSequence {
    private var next = 0uL
    private var originUs: Long? = null
    private var lastTimestampUs = 0L

    fun select(captureUs: Long): Pair<ULong, ULong> {
        if (next == ULong.MAX_VALUE) throw IOException("Media frame counter exhausted")
        // The encoder's capture clock can have a different origin from System.nanoTime().
        val origin = originUs ?: captureUs.also { originUs = it }
        lastTimestampUs = maxOf(lastTimestampUs, captureUs - origin)
        return next++ to lastTimestampUs.toULong()
    }
}
