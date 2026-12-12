// Encodes the v1 type and body of each control message and checks wire values.
package io.github.krsticlazar.kryptstream.protocol

import java.nio.ByteBuffer

const val PROTOCOL_VERSION = 1
const val MAX_CONTROL_MESSAGE_SIZE = 17

enum class Role(val wireValue: Int) {
    WINDOWS(1),
    ANDROID(2),
}

enum class Direction(val wireValue: Int) {
    ANDROID_CAMERA(1),
    WINDOWS_SCREEN(2),
}

sealed interface ControlMessage {
    data class Hello(val role: Role) : ControlMessage
    data class StartStream(val direction: Direction) : ControlMessage
    data object StopStream : ControlMessage
    data object KeyframeRequest : ControlMessage
    data class Ping(val timestampUs: ULong) : ControlMessage
    data class Pong(val timestampUs: ULong) : ControlMessage
    data class Stats(
        val frames: UInt,
        val udpBytes: UInt,
        val droppedFrames: UInt,
        val width: UShort,
        val height: UShort,
    ) : ControlMessage {
        init {
            require((width.toInt() == 0) == (height.toInt() == 0)) {
                "STATS dimensions must both be zero or both positive"
            }
        }
    }
    data object Bye : ControlMessage
    data class UdpPort(val port: UShort) : ControlMessage {
        init {
            require(port.toInt() != 0) { "UDP port must be positive" }
        }
    }

    fun encode(): ByteArray = when (this) {
        is Hello -> byteArrayOf(1, PROTOCOL_VERSION.toByte(), role.wireValue.toByte())
        is StartStream -> byteArrayOf(2, direction.wireValue.toByte())
        StopStream -> byteArrayOf(3)
        KeyframeRequest -> byteArrayOf(4)
        is Ping -> ByteBuffer.allocate(9).put(5).putLong(timestampUs.toLong()).array()
        is Pong -> ByteBuffer.allocate(9).put(6).putLong(timestampUs.toLong()).array()
        is Stats -> ByteBuffer.allocate(17).put(7)
            .putInt(frames.toInt()).putInt(udpBytes.toInt()).putInt(droppedFrames.toInt())
            .putShort(width.toShort()).putShort(height.toShort()).array()
        Bye -> byteArrayOf(8)
        is UdpPort -> ByteBuffer.allocate(3).put(9).putShort(port.toShort()).array()
    }

    companion object {
        fun decode(bytes: ByteArray): ControlMessage {
            require(bytes.isNotEmpty()) { "Missing control message type" }
            val body = ByteBuffer.wrap(bytes)
            val type = body.get().toInt()
            val length = when (type) {
                1, 9 -> 3
                2 -> 2
                3, 4, 8 -> 1
                5, 6 -> 9
                7 -> 17
                else -> throw IllegalArgumentException("Unknown control message type")
            }
            require(bytes.size == length) { "Wrong control message length" }
            return when (type) {
                1 -> {
                    require(body.get().toInt() == PROTOCOL_VERSION) { "Unsupported HELLO version" }
                    val role = body.get().toInt()
                    Hello(requireNotNull(Role.entries.find { it.wireValue == role }) { "Invalid device role" })
                }
                2 -> {
                    val direction = body.get().toInt()
                    StartStream(requireNotNull(Direction.entries.find { it.wireValue == direction }) {
                        "Invalid stream direction"
                    })
                }
                3 -> StopStream
                4 -> KeyframeRequest
                5 -> Ping(body.long.toULong())
                6 -> Pong(body.long.toULong())
                7 -> Stats(
                    body.int.toUInt(), body.int.toUInt(), body.int.toUInt(),
                    body.short.toUShort(), body.short.toUShort(),
                )
                8 -> Bye
                9 -> UdpPort(body.short.toUShort())
                else -> error("Control message type was already checked")
            }
        }
    }
}
