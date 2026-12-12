package io.github.krsticlazar.kryptstream

import io.github.krsticlazar.kryptstream.net.FrameSequence
import org.junit.Assert.assertEquals
import org.junit.Test

class FrameSequenceTest {
    @Test
    fun usesCaptureDeltasRegardlessOfClockBase() {
        for (firstCaptureUs in listOf(100L, 8_000_000_000L)) {
            val sequence = FrameSequence()

            assertEquals(0uL to 0uL, sequence.select(firstCaptureUs))
            assertEquals(1uL to 33_333uL, sequence.select(firstCaptureUs + 33_333))
            assertEquals(2uL to 33_333uL, sequence.select(firstCaptureUs + 33_332))
            assertEquals(3uL to 2_000_000uL, sequence.select(firstCaptureUs + 2_000_000))
        }
    }
}
