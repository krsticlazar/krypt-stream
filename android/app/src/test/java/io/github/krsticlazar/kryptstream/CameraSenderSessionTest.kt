// Exercises a Windows-coordinated camera stream with real TCP and UDP sockets.
package io.github.krsticlazar.kryptstream

import io.github.krsticlazar.kryptstream.net.AndroidSession
import io.github.krsticlazar.kryptstream.net.CaptureOutput
import io.github.krsticlazar.kryptstream.net.MAX_FRAME_SIZE
import io.github.krsticlazar.kryptstream.net.VideoCapture
import io.github.krsticlazar.kryptstream.net.readControlFrame
import io.github.krsticlazar.kryptstream.net.writeControlFrame
import io.github.krsticlazar.kryptstream.protocol.AvcPicture
import io.github.krsticlazar.kryptstream.protocol.ControlMessage
import io.github.krsticlazar.kryptstream.protocol.Direction
import io.github.krsticlazar.kryptstream.protocol.MediaDatagram
import io.github.krsticlazar.kryptstream.protocol.Role
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.net.DatagramPacket
import java.net.DatagramSocket
import java.net.InetAddress
import java.net.InetSocketAddress
import java.net.ServerSocket
import java.net.Socket
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean

class CameraSenderSessionTest {
    private val local = InetAddress.getByName("127.0.0.1")
    private val start = ControlMessage.StartStream(Direction.ANDROID_CAMERA)

    @Test
    fun waitsForAgreedPathStartsWithIdrAndRestartsWithFreshPortAndNextCounter() {
        val captures = LinkedBlockingQueue<FakeCapture>()
        ServerSocket(0, 1, local).use { server ->
            server.soTimeout = 3_000
            val session = AndroidSession.start(
                listOf(server.localSocketAddress as InetSocketAddress),
                factory = { FakeCapture(it).also(captures::add) },
                onEvent = {},
            )
            try {
                server.accept().use { tcp ->
                    tcp.soTimeout = 3_000
                    assertEquals(ControlMessage.Hello(Role.ANDROID), tcp.receive())
                    tcp.send(ControlMessage.Hello(Role.WINDOWS))
                    DatagramSocket(InetSocketAddress(local, 0)).use { udp ->
                        udp.soTimeout = 3_000
                        tcp.send(start)
                        val firstPort = (tcp.receive() as ControlMessage.UdpPort).port.toInt()
                        tcp.send(ControlMessage.UdpPort(udp.localPort.toUShort()))
                        tcp.send(ControlMessage.KeyframeRequest)
                        DatagramSocket(InetSocketAddress(local, 0)).use { wrongSource ->
                            wrongSource.openPath(firstPort)
                        }
                        udp.openPath(firstPort, byteArrayOf(1, 0))
                        udp.openPath(firstPort, byteArrayOf(2))
                        assertNull(captures.poll(180, TimeUnit.MILLISECONDS))
                        udp.openPath(firstPort)
                        val first = captures.next()
                        val requestAt = first.requests.next()
                        tcp.send(ControlMessage.KeyframeRequest)
                        tcp.send(ControlMessage.KeyframeRequest)
                        tcp.send(ControlMessage.Ping(17uL))
                        assertEquals(ControlMessage.Pong(17uL), tcp.receive())

                        first.output.size(1280, 720)
                        val captureUs = System.nanoTime() / 1_000
                        first.output.picture(AvcPicture(byteArrayOf(6), false), captureUs - 1_000)
                        first.output.picture(AvcPicture(ByteArray(1180) { 7 }, true), captureUs)
                        val head = udp.receiveMedia()
                        val tail = udp.receiveMedia()
                        assertEquals(0uL, head.header.frameCounter)
                        assertEquals(1, head.header.flags)
                        assertEquals(0, head.header.fragIndex)
                        assertEquals(1, tail.header.fragIndex)
                        assertEquals(head.header.timestampUs, tail.header.timestampUs)
                        assertEquals(0uL, tail.header.frameCounter)
                        assertNull(first.requests.poll(300, TimeUnit.MILLISECONDS))
                        tcp.send(ControlMessage.KeyframeRequest)
                        val nextRequestAt = first.requests.next()
                        assertTrue(nextRequestAt - requestAt >= 250_000_000)

                        val stats = tcp.receive() as ControlMessage.Stats
                        assertEquals(ControlMessage.Stats(1u, 1234u, 1u, 1280u, 720u), stats)
                        first.output.picture(
                            AvcPicture(ByteArray(MAX_FRAME_SIZE + 1), false),
                            System.nanoTime() / 1_000,
                        )
                        tcp.send(ControlMessage.StopStream)
                        assertEquals(ControlMessage.StopStream, tcp.receive())
                        assertTrue(first.closed.get())
                        DatagramSocket(InetSocketAddress(local, firstPort)).close()

                        tcp.send(start)
                        val secondPort = (tcp.receive() as ControlMessage.UdpPort).port.toInt()
                        assertNotEquals(firstPort, secondPort)
                        tcp.send(ControlMessage.UdpPort(udp.localPort.toUShort()))
                        udp.openPath(secondPort)
                        // An opening that reached Android before its port exchange can be retried.
                        val second = captures.poll(250, TimeUnit.MILLISECONDS) ?: run {
                            udp.openPath(secondPort)
                            captures.next()
                        }
                        second.output.picture(AvcPicture(byteArrayOf(7), true), System.nanoTime() / 1_000)
                        val afterRestart = udp.receiveMedia()
                        assertEquals(2uL, afterRestart.header.frameCounter)
                        assertTrue(afterRestart.header.timestampUs > head.header.timestampUs)
                        tcp.send(ControlMessage.Bye)
                        assertNull(tcp.receive())
                        assertTrue(second.closed.get())
                    }
                }
            } finally {
                session.disconnect()
            }
        }
    }

    private fun DatagramSocket.openPath(port: Int, bytes: ByteArray = byteArrayOf(1)) {
        send(DatagramPacket(bytes, bytes.size, local, port))
    }

    private fun DatagramSocket.receiveMedia(): MediaDatagram {
        val packet = DatagramPacket(ByteArray(1201), 1201)
        receive(packet)
        return MediaDatagram.decode(packet.data.copyOf(packet.length))
    }

    private fun Socket.send(message: ControlMessage) = writeControlFrame(getOutputStream(), message)

    private fun Socket.receive(): ControlMessage? {
        while (true) {
            val message = readControlFrame(getInputStream())
            if (message !is ControlMessage.Ping) return message
            send(ControlMessage.Pong(message.timestampUs))
        }
    }

    private fun <T> LinkedBlockingQueue<T>.next(): T =
        checkNotNull(poll(3, TimeUnit.SECONDS)) { "Capture event did not arrive" }

    private class FakeCapture(val output: CaptureOutput) : VideoCapture {
        val requests = LinkedBlockingQueue<Long>()
        val closed = AtomicBoolean()
        override fun requestIdr() {
            requests.add(System.nanoTime())
        }

        override fun close() {
            closed.set(true)
        }
    }
}
