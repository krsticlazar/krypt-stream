// Checks that sender statistics keep each event in its own completed second.
package io.github.krsticlazar.kryptstream

import io.github.krsticlazar.kryptstream.net.StreamStats
import io.github.krsticlazar.kryptstream.protocol.ControlMessage
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class SenderStatsTest {
    @Test
    fun bucketBoundariesKeepDropsBytesAndDimensionsInTheirDetectionSecond() {
        val stats = StreamStats(0)
        stats.bytes(999_999_999, 1200)
        assertTrue(stats.takeComplete(999_999_999).isEmpty())
        stats.size(1_000_000_000, 1280, 720)
        stats.drop(1_000_000_001)
        stats.bytes(1_100_000_000, 88)
        stats.frame(1_100_000_001)
        assertEquals(
            listOf(
                ControlMessage.Stats(0u, 1200u, 0u, 0u, 0u),
                ControlMessage.Stats(1u, 88u, 1u, 1280u, 720u),
                ControlMessage.Stats(0u, 0u, 0u, 1280u, 720u),
            ),
            stats.takeComplete(3_000_000_000),
        )
    }

    @Test
    fun udpByteCountsSaturate() {
        val stats = StreamStats(0)
        repeat(3) { stats.bytes(it.toLong(), Int.MAX_VALUE) }
        assertEquals(UInt.MAX_VALUE, stats.takeComplete(1_000_000_000).single().udpBytes)
    }
}
