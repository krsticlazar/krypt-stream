// Covers v1 transport and validation boundaries that the shared TSV rows do not exercise.
package io.github.krsticlazar.kryptstream

import io.github.krsticlazar.kryptstream.net.DropReason
import io.github.krsticlazar.kryptstream.net.MAX_FRAME_SIZE
import io.github.krsticlazar.kryptstream.net.Reassembler
import io.github.krsticlazar.kryptstream.net.ReassemblyEvent
import io.github.krsticlazar.kryptstream.net.fragmentFrame
import io.github.krsticlazar.kryptstream.net.readControlFrame
import io.github.krsticlazar.kryptstream.protocol.ControlMessage
import io.github.krsticlazar.kryptstream.protocol.MAX_FRAGMENTS
import io.github.krsticlazar.kryptstream.protocol.MAX_MEDIA_DATAGRAM_SIZE
import io.github.krsticlazar.kryptstream.protocol.MediaDatagram
import io.github.krsticlazar.kryptstream.protocol.QrPayload
import io.github.krsticlazar.kryptstream.protocol.parseManualAddress
import io.github.krsticlazar.kryptstream.protocol.validateAccessUnit
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.EOFException
import java.io.FilterInputStream
import java.io.IOException
import java.time.Duration

class ProtocolBoundaryTest {
    @Test
    fun blockingFramingHandlesSplitAndAdjacentFrames() {
        val input = object : FilterInputStream(hexBytes("0000000905ffffffffffffffff0000000108").inputStream()) {
            override fun read(bytes: ByteArray, offset: Int, length: Int): Int =
                super.read(bytes, offset, minOf(1, length))
        }
        assertEquals(ControlMessage.Ping(ULong.MAX_VALUE), readControlFrame(input))
        assertEquals(ControlMessage.Bye, readControlFrame(input))
        assertNull(readControlFrame(input))
        assertThrows(EOFException::class.java) { readControlFrame(hexBytes("000000").inputStream()) }
        assertThrows(IOException::class.java) { readControlFrame(hexBytes("ffffffff").inputStream()) }
    }

    @Test
    fun pairingChecksManualSyntaxAndQrSize() {
        val address = parseManualAddress("223.0.255.1:65535")
        assertEquals("223.0.255.1", address.address.hostAddress)
        assertEquals(65535, address.port)
        for (invalid in listOf(
            "0.1.2.3:1", "127.1.2.3:1", "224.1.2.3:1", "1.2.3.256:1",
            "1.2.3:1", "1.2.3.4:0", "1.2.3.4:65536", "1.2.3.4:+1", "1.2.3.4:01",
            "1.02.3.4:1", "1.2.3.4:1 ", "1.2.3.4:1:2", "1.2.3.4:\uFF11", "localhost:1",
        )) {
            assertThrows(invalid, IllegalArgumentException::class.java) { parseManualAddress(invalid) }
        }
        val prefix = "kryptstream://v1/1/"
        val exact = prefix + (10..107).joinToString(",") { "10.0.0.$it" } + ",10.0.0.1,10.0.0.2"
        assertEquals(1024, exact.length)
        assertEquals(exact, QrPayload.decode(exact).encode())
        for (invalid in listOf(exact + "1", prefix, prefix + "10.0.0.4,", prefix + "%31.0.0.4")) {
            assertThrows(IllegalArgumentException::class.java) { QrPayload.decode(invalid) }
        }
    }

    @Test
    fun annexBRejectsInvalidFramingSlicesAndFlags() {
        assertEquals(listOf(1), validateAccessUnit(hexBytes("000000014180"), false))
        for (invalid in listOf(
            "", "0000014180", "0000000141800000014180", "00000001", "00000001418000",
            "00000001c180", "000000016780", "000000014180000000014580", "000000014180000000014280",
        )) {
            assertThrows(invalid, IllegalArgumentException::class.java) {
                validateAccessUnit(hexBytes(invalid), false)
            }
        }
        assertThrows(IllegalArgumentException::class.java) {
            validateAccessUnit(hexBytes("000000014580"), true)
        }
        assertThrows(IllegalArgumentException::class.java) {
            validateAccessUnit(hexBytes("000000016780000000016880000000014580"), false)
        }
    }

    @Test
    fun fragmenterMatchesGoldenPacketsAndFrameLimits() {
        val vectors = wireVectors().associateBy { it.name }
        val first = vectors.getValue("idr_0").bytes
        val header = MediaDatagram.decode(first).header
        val fragmented = fragmentFrame(
            vectors.getValue("idr_frame").bytes, header.frameCounter, header.timestampUs, header.isIdr,
        )
        assertEquals(2, fragmented.size)
        assertArrayEquals(first, fragmented[0])
        assertArrayEquals(vectors.getValue("idr_1").bytes, fragmented[1])

        val full = fragmentFrame(ByteArray(MAX_FRAME_SIZE), 0u, 0u, false)
        assertEquals(MAX_FRAGMENTS, full.size)
        assertTrue(full.all { it.size == MAX_MEDIA_DATAGRAM_SIZE })
        assertEquals(MAX_FRAGMENTS - 1, MediaDatagram.decode(full.last()).header.fragIndex)
        for (size in listOf(0, MAX_FRAME_SIZE + 1)) {
            assertThrows(IllegalArgumentException::class.java) { fragmentFrame(ByteArray(size), 0u, 0u, false) }
        }
    }

    @Test
    fun unsignedGapAndMalformedPacketPreserveReassemblyState() {
        val receiver = Reassembler()
        val start = Duration.ZERO
        val first = fragmentFrame(ByteArray(1174), 0u, 4u, false)
        val last = fragmentFrame(byteArrayOf(7), ULong.MAX_VALUE, 5u, true).single()
        assertTrue(receiver.receive(first[0], start).isEmpty())
        assertTrue(receiver.receive(last + 0.toByte(), start).isEmpty())
        assertEquals(Duration.ofMillis(100), receiver.deadline)

        val events = receiver.receive(last, Duration.ofMillis(1))
        assertEquals(3, events.size)
        assertEquals(ReassemblyEvent.Dropped(0u, DropReason.SUPERSEDED), events[0])
        assertEquals(ReassemblyEvent.Gap(1u, ULong.MAX_VALUE - 1u), events[1])
        val frame = events[2] as ReassemblyEvent.Completed
        assertEquals(ULong.MAX_VALUE, frame.counter)
        assertEquals(5uL, frame.timestampUs)
        assertTrue(frame.isIdr)
        assertArrayEquals(byteArrayOf(7), frame.bytes)
        assertNull(receiver.deadline)
        assertTrue(receiver.receive(first[1], Duration.ofMillis(2)).isEmpty())
    }
}
