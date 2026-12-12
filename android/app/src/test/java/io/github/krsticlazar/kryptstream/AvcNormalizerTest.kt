// Verifies encoder output normalization and the SPS/PPS selected by an IDR slice.
package io.github.krsticlazar.kryptstream

import io.github.krsticlazar.kryptstream.protocol.AvcNormalizer
import io.github.krsticlazar.kryptstream.protocol.validateAccessUnit
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertThrows
import org.junit.Test

class AvcNormalizerTest {
    private val sps0 = byteArrayOf(0x67, 66, 0x40, 31, 0xC0.toByte())
    private val sps1 = byteArrayOf(0x67, 66, 0x40, 31, 0x50)
    private val pps0 = byteArrayOf(0x68, 0xE0.toByte())
    private val pps1 = byteArrayOf(0x68, 0x4A)
    private val idr0 = byteArrayOf(0x65, 0xBC.toByte())
    private val idr1 = byteArrayOf(0x65, 0xB5.toByte())
    private val sei = byteArrayOf(0x06, 0x80.toByte())

    @Test
    fun annexBPaddingIsRemovedAndIdrGetsTheSetsItReferences() {
        val avc = AvcNormalizer()
        assertNull(avc.picture(annexB(sps0, pps0, sps1, pps1)))
        val output = checkNotNull(avc.picture(byteArrayOf(0) + shortPrefix(sei) + shortPrefix(idr0) + byteArrayOf(0, 0)))
        assertArrayEquals(annexB(sps0, pps0, sei, idr0), output.bytes)
        assertEquals(listOf(7, 8, 6, 5), validateAccessUnit(output.bytes, output.isIdr))
    }

    @Test
    fun lengthPrefixedPicturesGetCachedParameterSetsFromAvcC() {
        val avc = AvcNormalizer()
        avc.configure(
            byteArrayOf(1, 66, 0x40, 31, 0xFD.toByte(), 0xE1.toByte()) +
                prefixed(sps1) + byteArrayOf(1) + prefixed(pps1),
        )
        val output = checkNotNull(avc.picture(prefixed(idr1)))
        assertArrayEquals(annexB(sps1, pps1, idr1), output.bytes)
    }

    @Test
    fun fourByteLengthsCanBeginWithAnAnnexBPrefix() {
        val avc = AvcNormalizer()
        val slice = ByteArray(300) { 0x40 }.also { it[0] = 0x41 }
        val output = checkNotNull(avc.picture(byteArrayOf(0, 0, 1, 44) + slice))
        assertArrayEquals(annexB(slice), output.bytes)
    }

    @Test
    fun rejectsMissingParameterSetsMixedSlicesAndInvalidLengths() {
        val avc = AvcNormalizer()
        assertThrows(IllegalArgumentException::class.java) { avc.picture(annexB(idr0)) }
        assertThrows(IllegalArgumentException::class.java) {
            avc.picture(annexB(sps0, pps0, idr0, byteArrayOf(0x41, 0x80.toByte())))
        }
        assertThrows(IllegalArgumentException::class.java) { avc.picture(byteArrayOf(0, 0, 0, 8, 0x41)) }
    }

    private fun prefixed(nal: ByteArray) = byteArrayOf(0, nal.size.toByte()) + nal
    private fun shortPrefix(nal: ByteArray) = byteArrayOf(0, 0, 1) + nal
    private fun annexB(vararg nals: ByteArray) =
        nals.fold(byteArrayOf()) { bytes, nal -> bytes + byteArrayOf(0) + shortPrefix(nal) }
}
