// Keeps the Android sender's frame counter and monotonic clock across stream restarts.
package io.github.krsticlazar.kryptstream.net

import java.io.IOException

internal class FrameSequence(private val originNs: Long) {
    private var next = 0uL
    private var lastTimestampUs = 0L

    fun select(captureUs: Long): Pair<ULong, ULong> {
        if (next == ULong.MAX_VALUE) throw IOException("Media frame counter exhausted")
        lastTimestampUs = maxOf(lastTimestampUs, captureUs - originNs / 1_000)
        return next++ to lastTimestampUs.toULong()
    }
}
