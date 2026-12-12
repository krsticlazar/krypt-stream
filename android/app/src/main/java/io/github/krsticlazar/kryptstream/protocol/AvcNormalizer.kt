// Converts encoder AVC output to wire Annex-B and adds the active SPS/PPS to IDRs.
package io.github.krsticlazar.kryptstream.protocol

import java.io.ByteArrayOutputStream
import java.nio.ByteBuffer

private val START_CODE = byteArrayOf(0, 0, 0, 1)

internal data class AvcPicture(val bytes: ByteArray, val isIdr: Boolean)

internal class AvcNormalizer {
    private val sequences = mutableMapOf<Int, ByteArray>()
    private val pictures = mutableMapOf<Int, Pair<Int, ByteArray>>()
    private var lengthSize: Int? = null

    fun configure(bytes: ByteArray) {
        if (bytes.firstOrNull() == 1.toByte()) {
            val record = ByteBuffer.wrap(bytes)
            require(record.remaining() >= 7) { "Incomplete AVC configuration record" }
            record.position(4)
            val size = (record.get().toInt() and 3) + 1
            repeat(record.get().toInt() and 31) { cache(readNal(record, 2)) }
            require(record.hasRemaining()) { "Missing PPS count" }
            repeat(record.get().toInt() and 255) { cache(readNal(record, 2)) }
            lengthSize = size
        } else {
            val firstType = bytes.firstOrNull()?.toInt()?.and(31)
            val nals = if (firstType in 7..8) listOf(bytes) else split(bytes)
            nals.forEach(::cache)
        }
    }

    fun picture(bytes: ByteArray): AvcPicture? {
        val nals = split(bytes)
        val types = nals.map(::type)
        nals.forEach(::cache)
        val idr = 5 in types
        require(!idr || 1 !in types) { "Mixed IDR and non-IDR slices" }
        require(types.none { it in 2..4 }) { "Partitioned AVC slices" }
        if (!idr && 1 !in types) return null

        val output = ByteArrayOutputStream()
        if (idr) {
            val parameterIds = nals.filter { type(it) == 5 }.map { nal ->
                RbspBits(nal).run {
                    ue() // first_mb_in_slice
                    ue() // slice_type
                    ue() // pic_parameter_set_id
                }
            }.distinct()
            require(parameterIds.size == 1) { "IDR references multiple PPS IDs" }
            val (sequenceId, pps) = requireNotNull(pictures[parameterIds.single()]) { "Missing active PPS" }
            val sps = requireNotNull(sequences[sequenceId]) { "Missing active SPS" }
            output.writeNal(sps)
            output.writeNal(pps)
        }
        nals.filter { type(it) !in 7..8 }.forEach { output.writeNal(it) }
        return AvcPicture(output.toByteArray(), idr)
    }

    private fun cache(nal: ByteArray) {
        when (type(nal)) {
            7 -> {
                require(nal.size >= 5 && nal[1] == 66.toByte() && (nal[2].toInt() and 0x40) != 0) {
                    "Encoder SPS is outside Constrained Baseline"
                }
                val id = RbspBits(nal, 4).ue()
                require(id in 0..31) { "Invalid SPS ID" }
                sequences[id] = nal
            }
            8 -> {
                val bits = RbspBits(nal)
                val id = bits.ue()
                val sequenceId = bits.ue()
                require(id in 0..255 && sequenceId in 0..31) { "Invalid PPS IDs" }
                pictures[id] = sequenceId to nal
            }
        }
    }

    private fun split(bytes: ByteArray): List<ByteArray> {
        val first = startCode(bytes, 0)
        // A four-byte length in 256..511 also begins with a three-byte start code.
        if (lengthSize != null || first == 0) {
            try {
                return splitLengths(bytes, lengthSize ?: 4).also { it.forEach(::type) }
            } catch (_: IllegalArgumentException) {
                // Try Annex-B below if it has a start code.
            }
        }
        if (first < 0 || (0 until first).any { bytes[it] != 0.toByte() }) {
            return splitLengths(bytes, lengthSize ?: 4)
        }
        val nals = mutableListOf<ByteArray>()
        var start = first + 3
        while (true) {
            val next = startCode(bytes, start)
            var end = if (next < 0) bytes.size else next
            while (end > start && bytes[end - 1] == 0.toByte()) end--
            require(end > start) { "Empty AVC NAL" }
            nals.add(bytes.copyOfRange(start, end))
            if (next < 0) return nals
            start = next + 3
        }
    }

    private fun splitLengths(bytes: ByteArray, size: Int): List<ByteArray> {
        val buffer = ByteBuffer.wrap(bytes)
        require(buffer.hasRemaining()) { "Empty AVC buffer" }
        return buildList {
            while (buffer.hasRemaining()) add(readNal(buffer, size))
        }
    }

    private fun readNal(buffer: ByteBuffer, size: Int): ByteArray {
        require(buffer.remaining() >= size) { "Truncated AVC length" }
        var length = 0L
        repeat(size) { length = (length shl 8) or (buffer.get().toLong() and 255) }
        require(length in 1..buffer.remaining().toLong()) { "Invalid AVC length" }
        return ByteArray(length.toInt()).also { buffer.get(it) }
    }

    private fun startCode(bytes: ByteArray, from: Int): Int =
        (from..bytes.size - 3).firstOrNull { index ->
            bytes[index] == 0.toByte() && bytes[index + 1] == 0.toByte() && bytes[index + 2] == 1.toByte()
        } ?: -1

    private fun type(nal: ByteArray): Int {
        require(nal.isNotEmpty() && nal[0] >= 0 && nal.last() != 0.toByte()) { "Invalid AVC NAL" }
        return nal[0].toInt() and 31
    }

    private fun ByteArrayOutputStream.writeNal(nal: ByteArray) {
        write(START_CODE)
        write(nal)
    }
}
