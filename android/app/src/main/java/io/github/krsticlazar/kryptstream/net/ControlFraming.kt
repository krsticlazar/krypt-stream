// Reads and writes one control frame over a blocking byte stream.
package io.github.krsticlazar.kryptstream.net

import io.github.krsticlazar.kryptstream.protocol.ControlMessage
import io.github.krsticlazar.kryptstream.protocol.MAX_CONTROL_MESSAGE_SIZE
import java.io.DataInputStream
import java.io.IOException
import java.io.InputStream
import java.io.OutputStream
import java.nio.ByteBuffer

// Null means clean EOF between frames. Partial frames throw EOFException.
fun readControlFrame(input: InputStream): ControlMessage? {
    val first = input.read()
    if (first == -1) return null
    val reader = DataInputStream(input)
    val length = (first shl 24) or (reader.readUnsignedByte() shl 16) or
        (reader.readUnsignedByte() shl 8) or reader.readUnsignedByte()
    if (length !in 1..MAX_CONTROL_MESSAGE_SIZE) throw IOException("Invalid control frame length")
    val message = ByteArray(length)
    reader.readFully(message)
    return try {
        ControlMessage.decode(message)
    } catch (invalid: IllegalArgumentException) {
        throw IOException("Invalid control message: ${invalid.message}", invalid)
    }
}

fun writeControlFrame(output: OutputStream, message: ControlMessage) {
    val bytes = message.encode()
    val frame = ByteBuffer.allocate(Int.SIZE_BYTES + bytes.size)
        .putInt(bytes.size).put(bytes).array()
    output.write(frame)
}
