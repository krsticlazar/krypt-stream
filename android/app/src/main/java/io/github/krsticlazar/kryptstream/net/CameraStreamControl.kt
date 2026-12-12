// Applies Windows stream commands and keeps the session's UDP ports unique.
package io.github.krsticlazar.kryptstream.net

import io.github.krsticlazar.kryptstream.protocol.ControlMessage
import io.github.krsticlazar.kryptstream.protocol.Direction
import java.io.IOException
import java.net.InetAddress
import java.net.InetSocketAddress
import java.net.SocketTimeoutException
import java.nio.channels.DatagramChannel

internal class CameraStreamControl(
    private val localAddress: InetAddress,
    private val remoteAddress: InetAddress,
    originNs: Long,
    private val factory: CaptureFactory,
    private val send: (ControlMessage) -> Unit,
) : AutoCloseable {
    private val usedPorts = mutableSetOf<Int>()
    private val sequence = FrameSequence(originNs)
    private var sender: CameraSender? = null

    fun handle(message: ControlMessage) {
        val current = sender
        when (message) {
            is ControlMessage.StartStream -> {
                if (current != null || message.direction != Direction.ANDROID_CAMERA) unexpected()
                val deadline = System.nanoTime() + CONTROL_TIMEOUT_MS * 1_000_000L
                val stream = CameraSender(bind(deadline), sequence, factory, deadline)
                sender = stream
                send(ControlMessage.UdpPort(stream.localPort.toUShort()))
            }
            is ControlMessage.UdpPort -> {
                if (current == null || current.exchangeComplete) unexpected()
                current.agree(InetSocketAddress(remoteAddress, message.port.toInt()))
            }
            ControlMessage.StopStream -> {
                if (current == null || !current.exchangeComplete) unexpected()
                current.close(send)
                sender = null
                send(ControlMessage.StopStream)
            }
            ControlMessage.KeyframeRequest -> {
                if (current == null || !current.exchangeComplete) unexpected()
                current.requestIdr()
            }
            is ControlMessage.Stats -> {
                if (current == null || !current.exchangeComplete) unexpected()
            }
            else -> unexpected()
        }
    }

    fun poll() = sender?.poll(send)

    override fun close() {
        sender?.close()
        sender = null
    }

    private fun bind(deadline: Long): DatagramChannel {
        while (System.nanoTime() - deadline < 0) {
            val socket = DatagramChannel.open()
            try {
                socket.configureBlocking(false)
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
