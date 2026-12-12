// Checks v1 Annex-B framing and NAL types before an access unit reaches the codec.
package io.github.krsticlazar.kryptstream.protocol

fun validateAccessUnit(bytes: ByteArray, isIdr: Boolean): List<Int> {
    require(bytes.size >= 4 && bytes[0] == 0.toByte() && bytes[1] == 0.toByte() &&
        bytes[2] == 0.toByte() && bytes[3] == 1.toByte()
    ) { "Missing four-byte start code" }

    val types = mutableListOf<Int>()
    var start = 4
    var cursor = start
    while (cursor <= bytes.size - 3) {
        // Scan for the three-byte suffix so a short start code is also rejected.
        if (bytes[cursor] == 0.toByte() && bytes[cursor + 1] == 0.toByte() && bytes[cursor + 2] == 1.toByte()) {
            require(cursor > start && bytes[cursor - 1] == 0.toByte()) { "Three-byte Annex-B start code" }
            types.add(nalType(bytes, start, cursor - 1))
            start = cursor + 3
            cursor = start
        } else {
            cursor++
        }
    }
    types.add(nalType(bytes, start, bytes.size))

    val hasIdr = 5 in types
    val hasNonIdr = 1 in types
    require(hasIdr != hasNonIdr && hasIdr == isIdr) { "Missing or mixed slices, or incorrect IDR flag" }
    require(types.none { it in 2..4 }) { "Partitioned slices are outside v1" }
    require(!hasIdr || (types.size >= 2 && types[0] == 7 && types[1] == 8)) {
        "IDR must begin with SPS then PPS"
    }
    return types
}

private fun nalType(bytes: ByteArray, start: Int, end: Int): Int {
    require(start < end) { "Empty NAL unit" }
    val header = bytes[start].toUByte().toInt()
    require(header < 128 && bytes[end - 1] != 0.toByte()) {
        "Forbidden NAL header bit or Annex-B padding"
    }
    return header and 0x1f
}
