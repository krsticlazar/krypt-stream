// Reads AVC RBSP bits and Exp-Golomb values after removing emulation prevention bytes.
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

    fun se(): Int {
        val value = ue()
        return if (value % 2 == 0) -(value / 2) else value / 2 + 1
    }

    fun bit(): Int {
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
