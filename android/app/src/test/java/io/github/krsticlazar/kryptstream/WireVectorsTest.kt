// Runs every shared wire vector and checks decoded fields and encoded bytes.
package io.github.krsticlazar.kryptstream

import io.github.krsticlazar.kryptstream.net.readControlFrame
import io.github.krsticlazar.kryptstream.net.writeControlFrame
import io.github.krsticlazar.kryptstream.protocol.ControlMessage
import io.github.krsticlazar.kryptstream.protocol.MediaDatagram
import io.github.krsticlazar.kryptstream.protocol.MediaHeader
import io.github.krsticlazar.kryptstream.protocol.PROTOCOL_VERSION
import io.github.krsticlazar.kryptstream.protocol.QrPayload
import io.github.krsticlazar.kryptstream.protocol.decodePathOpen
import io.github.krsticlazar.kryptstream.protocol.encodePathOpen
import io.github.krsticlazar.kryptstream.protocol.validateAccessUnit
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertThrows
import org.junit.Test
import org.junit.runner.RunWith
import org.junit.runners.Parameterized
import java.io.ByteArrayOutputStream
import java.io.IOException

@RunWith(Parameterized::class)
class WireVectorsTest(private val name: String) {
    @Test
    fun matchesWireVector() {
        val row = vectors.getValue(name)
        val (kind, _, bytes, expected) = row
        if (expected.startsWith("reject=")) {
            when (kind) {
                "control" -> assertThrows(IOException::class.java) { readControlFrame(bytes.inputStream()) }
                "header" -> assertThrows(IllegalArgumentException::class.java) { MediaHeader.decode(bytes) }
                "media" -> assertThrows(IllegalArgumentException::class.java) { MediaDatagram.decode(bytes) }
                "udp_hello" -> assertThrows(IllegalArgumentException::class.java) { decodePathOpen(bytes) }
                "qr" -> assertThrows(IllegalArgumentException::class.java) { QrPayload.decode(bytes) }
                else -> error("Unknown rejected vector kind $kind")
            }
            return
        }

        val (actual, encoded) = when (kind) {
            "control" -> {
                val input = bytes.inputStream()
                val message = checkNotNull(readControlFrame(input))
                assertNull(readControlFrame(input))
                val output = ByteArrayOutputStream()
                writeControlFrame(output, message)
                controlFields(message) to output.toByteArray()
            }
            "header" -> MediaHeader.decode(bytes).let { headerFields(it) to it.encode() }
            "media" -> MediaDatagram.decode(bytes).let { headerFields(it.header) to it.encode() }
            "udp_hello" -> "version=${decodePathOpen(bytes)}" to encodePathOpen()
            "qr" -> {
                val qr = QrPayload.decode(bytes)
                val ips = qr.addresses.joinToString(",") { checkNotNull(it.hostAddress) }
                "version=$PROTOCOL_VERSION port=${qr.port} ips=$ips" to qr.encode().toByteArray(Charsets.US_ASCII)
            }
            "access_unit" -> {
                val idr = fields(expected).getValue("nal_types").split(',').contains("5")
                val types = validateAccessUnit(bytes, idr).joinToString(",")
                val actual = "bytes=${bytes.size} nal_types=$types"
                assertEquals(fields(expected), fields(actual))
                return
            }
            else -> error("Unknown wire vector kind $kind")
        }
        assertEquals(fields(expected), fields(actual))
        assertArrayEquals(bytes, encoded)
    }

    companion object {
        private val vectors = wireVectors().associateBy { it.name }

        @JvmStatic
        @Parameterized.Parameters(name = "{0}")
        fun names(): List<String> = vectors.keys.toList()
    }
}

private fun fields(text: String): Map<String, String> = text.split(' ').associate {
    val (field, value) = it.split('=', limit = 2)
    field to value
}

private fun controlFields(message: ControlMessage): String = when (message) {
    is ControlMessage.Hello -> "type=HELLO version=$PROTOCOL_VERSION role=${message.role.wireValue}"
    is ControlMessage.StartStream -> "type=START_STREAM direction=${message.direction.wireValue}"
    ControlMessage.StopStream -> "type=STOP_STREAM"
    ControlMessage.KeyframeRequest -> "type=KEYFRAME_REQUEST"
    is ControlMessage.Ping -> "type=PING t=${message.timestampUs}"
    is ControlMessage.Pong -> "type=PONG t=${message.timestampUs}"
    is ControlMessage.Stats -> "type=STATS frames=${message.frames} udp_bytes=${message.udpBytes} " +
        "dropped_frames=${message.droppedFrames} width=${message.width} height=${message.height}"
    ControlMessage.Bye -> "type=BYE"
    is ControlMessage.UdpPort -> "type=UDP_PORT port=${message.port}"
}

private fun headerFields(header: MediaHeader): String =
    "version=${header.version} mode=${header.mode} epoch=${header.epoch} " +
        "frame_counter=${header.frameCounter} frag_index=${header.fragIndex} " +
        "frag_count=${header.fragCount} timestamp_us=${header.timestampUs} " +
        "flags=${header.flags} payload_len=${header.payloadLen}"
