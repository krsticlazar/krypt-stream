// Splits a frame into v1 UDP datagrams in increasing fragment-index order.
package io.github.krsticlazar.kryptstream.net

import io.github.krsticlazar.kryptstream.protocol.MAX_FRAGMENTS
import io.github.krsticlazar.kryptstream.protocol.MAX_FRAGMENT_PAYLOAD_SIZE
import io.github.krsticlazar.kryptstream.protocol.MediaDatagram
import io.github.krsticlazar.kryptstream.protocol.MediaHeader
import io.github.krsticlazar.kryptstream.protocol.PROTOCOL_VERSION

const val MAX_FRAME_SIZE = MAX_FRAGMENTS * MAX_FRAGMENT_PAYLOAD_SIZE

fun fragmentFrame(frame: ByteArray, counter: ULong, timestampUs: ULong, isIdr: Boolean): List<ByteArray> {
    require(frame.size in 1..MAX_FRAME_SIZE) { "Invalid frame length" }
    val count = (frame.size + MAX_FRAGMENT_PAYLOAD_SIZE - 1) / MAX_FRAGMENT_PAYLOAD_SIZE
    return List(count) { index ->
        val start = index * MAX_FRAGMENT_PAYLOAD_SIZE
        val end = minOf(start + MAX_FRAGMENT_PAYLOAD_SIZE, frame.size)
        val header = MediaHeader(
            version = PROTOCOL_VERSION,
            mode = 0,
            epoch = 0,
            frameCounter = counter,
            fragIndex = index,
            fragCount = count,
            timestampUs = timestampUs,
            flags = if (isIdr) 1 else 0,
            payloadLen = end - start,
        )
        MediaDatagram(header, frame.copyOfRange(start, end)).encode()
    }
}
