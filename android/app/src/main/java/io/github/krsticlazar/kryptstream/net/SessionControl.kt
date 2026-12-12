// Runs HELLO deadlines and heartbeat work while the blocking frame reader waits for bytes.
package io.github.krsticlazar.kryptstream.net

import io.github.krsticlazar.kryptstream.protocol.ControlMessage
import io.github.krsticlazar.kryptstream.protocol.Direction
import java.io.EOFException
import java.io.IOException
import java.io.InputStream
import java.net.InetSocketAddress
import java.net.Socket
import java.net.SocketTimeoutException
import java.util.concurrent.TimeUnit

private val FRAME_TIMEOUT_NS = TimeUnit.MILLISECONDS.toNanos(CONTROL_TIMEOUT_MS.toLong())
private val PING_INTERVAL_NS = TimeUnit.SECONDS.toNanos(1)

internal class SessionControl(private val socket: Socket, private val disconnectRequested: () -> Boolean) {
    private val origin = System.nanoTime()
    private var frameDeadline = origin + FRAME_TIMEOUT_NS
    private var nextPing: Long? = null
    private var outstandingPing: ULong? = null
    private val input = socket.getInputStream()
    private val output = socket.getOutputStream()
    private var pollStreams: (() -> Unit)? = null

    init {
        socket.soTimeout = 100
        socket.tcpNoDelay = true
    }

    // Consume bytes through this adapter so readControlFrame keeps its position across timeouts.
    private val pollingInput = object : InputStream() {
        override fun read(): Int {
            while (true) {
                if (disconnectRequested()) throw IOException("Disconnected")
                checkDeadline()
                sendPingIfDue()
                pollStreams?.invoke()
                val value = try {
                    input.read()
                } catch (_: SocketTimeoutException) {
                    continue
                }
                checkDeadline()
                return value
            }
        }

        override fun read(bytes: ByteArray, offset: Int, length: Int): Int {
            // InputStream's default bulk read swallows IOExceptions after the first byte.
            if (length == 0) return 0
            val value = read()
            if (value == -1) return -1
            bytes[offset] = value.toByte()
            return 1
        }
    }

    fun send(message: ControlMessage) = writeControlFrame(output, message)

    fun receive(): ControlMessage? = try {
        readControlFrame(pollingInput)
    } catch (error: EOFException) {
        throw IOException("Peer closed during a control frame", error)
    }

    fun run(
        peer: InetSocketAddress,
        factory: CaptureFactory,
        target: ScreenTarget,
        takeRequest: () -> Direction?,
        onEvent: (SessionEvent) -> Unit,
    ) {
        val now = System.nanoTime()
        frameDeadline = now + FRAME_TIMEOUT_NS
        nextPing = now + PING_INTERVAL_NS
        if (disconnectRequested()) return
        onEvent(SessionEvent.Paired(peer))
        StreamControl(socket.localAddress, peer.address, factory, target, ::send, onEvent).use { streamControl ->
            pollStreams = { streamControl.poll(takeRequest()) }
            socket.soTimeout = 5
            runMessages(streamControl, onEvent)
        }
    }

    private fun runMessages(streamControl: StreamControl, onEvent: (SessionEvent) -> Unit) {
        while (true) {
            val message = receive() ?: return
            val receivedAt = System.nanoTime()
            when (message) {
                is ControlMessage.Ping -> send(ControlMessage.Pong(message.timestampUs))
                is ControlMessage.Pong -> if (outstandingPing == message.timestampUs) {
                    outstandingPing = null
                    val rtt = timestampUs(receivedAt) - message.timestampUs
                    onEvent(SessionEvent.RoundTrip(rtt.toLong()))
                }
                ControlMessage.Bye -> return
                else -> streamControl.handle(message)
            }
            frameDeadline = receivedAt + FRAME_TIMEOUT_NS
        }
    }

    private fun checkDeadline() {
        // The five-second window since the last valid frame also bounds any partial frame.
        if (System.nanoTime() - frameDeadline >= 0) {
            throw SocketTimeoutException(if (nextPing == null) "Windows HELLO timed out" else "Control frame timed out")
        }
    }

    private fun sendPingIfDue() {
        val due = nextPing ?: return
        val now = System.nanoTime()
        if (now - due < 0) return
        val timestamp = timestampUs(now)
        send(ControlMessage.Ping(timestamp))
        outstandingPing = timestamp
        nextPing = due + PING_INTERVAL_NS
    }

    private fun timestampUs(now: Long): ULong = TimeUnit.NANOSECONDS.toMicros(now - origin).toULong()
}
