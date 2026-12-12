// Encodes the fixed media header and validates complete UDP datagrams.
package io.github.krsticlazar.kryptstream.protocol

import java.nio.ByteBuffer

const val MEDIA_HEADER_SIZE = 27
const val MAX_MEDIA_DATAGRAM_SIZE = 1200
const val MEDIA_RECEIVE_BUFFER_SIZE = MAX_MEDIA_DATAGRAM_SIZE + 1
const val MAX_FRAGMENT_PAYLOAD_SIZE = MAX_MEDIA_DATAGRAM_SIZE - MEDIA_HEADER_SIZE
const val MAX_FRAGMENTS = 1024

data class MediaHeader(
    val version: Int,
    val mode: Int,
    val epoch: Int,
    val frameCounter: ULong,
    val fragIndex: Int,
    val fragCount: Int,
    val timestampUs: ULong,
    val flags: Int,
    val payloadLen: Int,
) {
    init {
        require(version == PROTOCOL_VERSION && mode == 0 && epoch == 0) {
            "Invalid v1 media version, mode or epoch"
        }
        require(flags in 0..1) { "Reserved media flag is set" }
        require(fragCount in 1..MAX_FRAGMENTS) { "Invalid fragment count" }
        require(fragIndex in 0 until fragCount) { "Fragment index is out of range" }
        require(payloadLen in 1..MAX_FRAGMENT_PAYLOAD_SIZE) { "Invalid fragment payload length" }
        require(fragIndex == fragCount - 1 || payloadLen == MAX_FRAGMENT_PAYLOAD_SIZE) {
            "Nonfinal fragment must have a full payload"
        }
    }

    val isIdr: Boolean get() = flags == 1

    fun encode(): ByteArray = ByteBuffer.allocate(MEDIA_HEADER_SIZE)
        .put(version.toByte()).put(mode.toByte()).putShort(epoch.toShort())
        .putLong(frameCounter.toLong()).putShort(fragIndex.toShort()).putShort(fragCount.toShort())
        .putLong(timestampUs.toLong()).put(flags.toByte()).putShort(payloadLen.toShort()).array()

    companion object {
        fun decode(bytes: ByteArray): MediaHeader {
            require(bytes.size == MEDIA_HEADER_SIZE) { "Wrong media header length" }
            val header = ByteBuffer.wrap(bytes)
            return MediaHeader(
                version = header.get().toUByte().toInt(),
                mode = header.get().toUByte().toInt(),
                epoch = header.short.toUShort().toInt(),
                frameCounter = header.long.toULong(),
                fragIndex = header.short.toUShort().toInt(),
                fragCount = header.short.toUShort().toInt(),
                timestampUs = header.long.toULong(),
                flags = header.get().toUByte().toInt(),
                payloadLen = header.short.toUShort().toInt(),
            )
        }
    }
}

data class MediaDatagram(val header: MediaHeader, val payload: ByteArray) {
    init {
        require(payload.size == header.payloadLen) { "Datagram payload does not match its header length" }
    }

    fun encode(): ByteArray = header.encode() + payload

    companion object {
        // Pass the exact received bytes from a buffer of at least MEDIA_RECEIVE_BUFFER_SIZE.
        fun decode(bytes: ByteArray): MediaDatagram {
            require(bytes.size in MEDIA_HEADER_SIZE..MAX_MEDIA_DATAGRAM_SIZE) {
                "Invalid media datagram length"
            }
            val header = MediaHeader.decode(bytes.copyOfRange(0, MEDIA_HEADER_SIZE))
            return MediaDatagram(header, bytes.copyOfRange(MEDIA_HEADER_SIZE, bytes.size))
        }
    }
}

fun encodePathOpen(): ByteArray = byteArrayOf(PROTOCOL_VERSION.toByte())

fun decodePathOpen(bytes: ByteArray): Int {
    require(bytes.size == 1 && bytes[0].toInt() == PROTOCOL_VERSION) {
        "Invalid UDP path-opening packet"
    }
    return PROTOCOL_VERSION
}
