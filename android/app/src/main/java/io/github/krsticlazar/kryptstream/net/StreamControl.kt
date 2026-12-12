// Applies Windows stream commands, relays local direction requests and keeps UDP ports unique.
package io.github.krsticlazar.kryptstream.net

import io.github.krsticlazar.kryptstream.protocol.ControlMessage
import io.github.krsticlazar.kryptstream.protocol.Direction
import java.io.IOException
import java.net.InetAddress
import java.net.InetSocketAddress
import java.net.SocketTimeoutException
import java.net.StandardSocketOptions
import java.nio.channels.DatagramChannel

private const val SCREEN_RECEIVE_BUFFER_BYTES = 4 * 1024 * 1024

internal class StreamControl(
    private val localAddress: InetAddress,
    private val remoteAddress: InetAddress,
    private val factory: CaptureFactory,
    private val target: ScreenTarget,
    private val send: (ControlMessage) -> Unit,
    private val onEvent: (SessionEvent) -> Unit,
) : AutoCloseable {
    private val usedPorts = mutableSetOf<Int>()
    private val sequence = FrameSequence()
    private var stream: MediaStream? = null
    private var direction: Direction? = null

    fun handle(message: ControlMessage) {
        val current = stream
        when (message) {
            is ControlMessage.StartStream -> {
                if (current != null) unexpected()
                val deadline = System.nanoTime() + CONTROL_TIMEOUT_MS * 1_000_000L
                val socket = bind(deadline, message.direction)
                val started = when (message.direction) {
                    Direction.ANDROID_CAMERA -> CameraSender(socket, sequence, factory, deadline)
                    Direction.WINDOWS_SCREEN -> ScreenReceiver(socket, target, deadline)
                }
                stream = started
                direction = message.direction
                send(ControlMessage.UdpPort(started.localPort.toUShort()))
                onEvent(SessionEvent.StreamChanged(direction, ready = false))
            }
            is ControlMessage.UdpPort -> {
                if (current == null || current.exchangeComplete) unexpected()
                current.agree(InetSocketAddress(remoteAddress, message.port.toInt()))
                onEvent(SessionEvent.StreamChanged(direction, ready = true))
            }
            ControlMessage.StopStream -> {
                if (current == null || !current.exchangeComplete) unexpected()
                stream = null
                direction = null
                current.close(send)
                send(ControlMessage.StopStream)
                onEvent(SessionEvent.StreamChanged(null, ready = true))
            }
            ControlMessage.KeyframeRequest -> {
                if (current !is CameraSender || !current.exchangeComplete) unexpected()
                current.requestIdr()
            }
            is ControlMessage.Stats -> {
                if (current == null || !current.exchangeComplete) unexpected()
            }
            else -> unexpected()
        }
    }

    fun poll(request: Direction?) {
        val current = stream
        if (request == Direction.ANDROID_CAMERA && request != direction &&
            (current == null || current.exchangeComplete)
        ) {
            send(ControlMessage.StartStream(request))
        }
        current?.poll(send)
    }

    override fun close() {
        stream?.close()
        stream = null
    }

    private fun bind(deadline: Long, direction: Direction): DatagramChannel {
        while (System.nanoTime() - deadline < 0) {
            val socket = DatagramChannel.open()
            try {
                socket.configureBlocking(false)
                if (direction == Direction.WINDOWS_SCREEN) {
                    socket.setOption(StandardSocketOptions.SO_RCVBUF, SCREEN_RECEIVE_BUFFER_BYTES)
                }
                socket.bind(InetSocketAddress(localAddress, 0))
                val port = (socket.localAddress as InetSocketAddress).port
                if (usedPorts.add(port)) return socket
            } catch (error: Exception) {
                socket.close()
                throw IOException("Could not bind media socket", error)
            }
            socket.close()
        }
        throw SocketTimeoutException("UDP port exchange timed out")
    }

    private fun unexpected(): Nothing = throw IOException("Unexpected control message")
}
