// Reads the Exp-Golomb IDs needed to match AVC slices to their parameter sets.
package io.github.krsticlazar.kryptstream.protocol

internal class RbspBits(private val nal: ByteArray, private var offset: Int = 1) {
    private var zeroBytes = 0
    private var current = 0
    private var remaining = 0

    fun ue(): Int {
        var zeros = 0
        while (bit() == 0) {
            require(++zeros <= 30) { "Invalid Exp-Golomb code" }
        }
        var value = 1
        repeat(zeros) { value = (value shl 1) or bit() }
        return value - 1
    }

    private fun bit(): Int {
        if (remaining == 0) {
            if (zeroBytes == 2 && nal.getOrNull(offset) == 3.toByte()) {
                offset++
                zeroBytes = 0
            }
            require(offset < nal.size) { "Truncated AVC parameter ID" }
            current = nal[offset++].toInt() and 255
            zeroBytes = if (current == 0) zeroBytes + 1 else 0
            remaining = 8
        }
        return (current shr --remaining) and 1
    }
}
