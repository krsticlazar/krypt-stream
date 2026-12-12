// Drives both directions over loopback TCP and UDP with a fake Windows peer and decoder.
package io.github.krsticlazar.kryptstream

import io.github.krsticlazar.kryptstream.net.AndroidSession
import io.github.krsticlazar.kryptstream.net.DecodeEvent
import io.github.krsticlazar.kryptstream.net.ScreenDecoder
import io.github.krsticlazar.kryptstream.net.ScreenTarget
import io.github.krsticlazar.kryptstream.net.SessionEvent
import io.github.krsticlazar.kryptstream.net.StreamControl
import io.github.krsticlazar.kryptstream.net.VideoCapture
import io.github.krsticlazar.kryptstream.net.fragmentFrame
import io.github.krsticlazar.kryptstream.net.readControlFrame
import io.github.krsticlazar.kryptstream.net.writeControlFrame
import io.github.krsticlazar.kryptstream.protocol.ControlMessage
import io.github.krsticlazar.kryptstream.protocol.Direction
import io.github.krsticlazar.kryptstream.protocol.Role
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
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

class ScreenReceiverSessionTest {
    private val local = InetAddress.getByName("127.0.0.1")
    private val idr = wireVectors().single { it.name == "idr_frame" }.bytes
    private val camera = ControlMessage.StartStream(Direction.ANDROID_CAMERA)
    private val screen = ControlMessage.StartStream(Direction.WINDOWS_SCREEN)

    @Test
    fun receivesLargeIdrBurstAndSubmitsFollowingPictureBeforeIdrOutput() {
        val decoder = FakeDecoder().apply { outputReady = false }
        val target = ScreenTarget()
        val messages = mutableListOf<ControlMessage>()
        target.attach { decoder }.use {
            udp().use { windows ->
                StreamControl(local, local, { error("Unexpected camera start") }, target, messages::add, {}).use { control ->
                    control.handle(screen)
                    val port = (messages.single() as ControlMessage.UdpPort).port.toInt()
                    control.handle(ControlMessage.UdpPort(windows.localPort.toUShort()))
                    windows.assertOpener(port)

                    // Append an AVC filler NAL to make an IDR burst well above 64 KiB.
                    val largeIdr = idr + byteArrayOf(0, 0, 0, 1, 0x0c) +
                        ByteArray(128 * 1024) { 0xff.toByte() } + byteArrayOf(0x80.toByte())
                    fragmentFrame(largeIdr, 0u, 0u, true).forEach { windows.send(port, it) }
                    // Queue the entire burst before letting the receiver drain it.
                    repeat(2) { control.poll(null) }
                    assertEquals("The full IDR must survive the burst", listOf(1L), decoder.pictures.toList())

                    val nonIdr = byteArrayOf(0, 0, 0, 1, 0x41, 0x7f)
                    fragmentFrame(nonIdr, 1u, 1u, false).forEach { windows.send(port, it) }
                    control.poll(null)
                    assertEquals("The next picture must queue before IDR output", listOf(1L, 2L), decoder.pictures.toList())
                    decoder.outputReady = true
                    control.poll(null)
                }
            }
        }
    }

    @Test
    fun ignoresLocalScreenRequestThenSwitchesBothWaysAndRecoversScreenPlayback() {
        val decoders = LinkedBlockingQueue<FakeDecoder>()
        val captures = LinkedBlockingQueue<FakeCamera>()
        val events = LinkedBlockingQueue<SessionEvent>()
        val target = ScreenTarget()
        fun attach() = target.attach { FakeDecoder().also(decoders::add) }
        val firstSurface = attach()
        ServerSocket(0, 1, local).use { server ->
            server.soTimeout = 3_000
            val session = AndroidSession.start(
                listOf(server.localSocketAddress as InetSocketAddress),
                factory = { FakeCamera().also(captures::add) },
                target = target,
                onEvent = events::add,
            )
            try {
                server.accept().use { tcp ->
                    tcp.soTimeout = 3_000
                    assertEquals(ControlMessage.Hello(Role.ANDROID), tcp.receive())
                    tcp.send(ControlMessage.Hello(Role.WINDOWS))
                    udp().use { windows ->
                        val cameraPort = tcp.start(camera, windows)
                        windows.send(cameraPort, byteArrayOf(1))
                        val firstCamera = captures.next()
                        session.requestDirection(Direction.WINDOWS_SCREEN)
                        tcp.send(ControlMessage.KeyframeRequest)
                        firstCamera.keyframeRequests.next()
                        tcp.send(ControlMessage.Ping(8u))
                        var reply = tcp.receive()
                        while (reply is ControlMessage.Stats) reply = tcp.receive()
                        assertEquals(ControlMessage.Pong(8u), reply)
                        assertTrue(!firstCamera.closed.get())

                        // Windows starts the switch after a local Share screen action.
                        tcp.stop()
                        assertTrue(firstCamera.closed.get())
                        assertPortReleased(cameraPort)

                        val screenPort = tcp.start(screen, windows)
                        assertTrue(screenPort != cameraPort)
                        windows.assertOpener(screenPort)
                        val packets = fragmentFrame(idr, 42u, 1u, true)
                        udp().use { wrongPeer -> packets.forEach { wrongPeer.send(screenPort, it) } }
                        val oversized = packets.first().copyOf(1_300)
                        windows.send(screenPort, oversized)
                        windows.assertOpener(screenPort)
                        assertEquals(ControlMessage.KeyframeRequest, tcp.receive())
                        assertNull(decoders.poll())
                        packets.reversed().forEach { windows.send(screenPort, it) }
                        val firstDecoder = decoders.next()
                        firstDecoder.pictures.next()

                        val stats = tcp.receive() as ControlMessage.Stats
                        assertEquals(1u, stats.frames)
                        assertEquals((oversized.size + packets.sumOf { it.size }).toUInt(), stats.udpBytes)
                        assertEquals(0u, stats.droppedFrames)
                        assertEquals(96.toUShort(), stats.width)
                        assertEquals(64.toUShort(), stats.height)

                        val incomplete = fragmentFrame(ByteArray(1_180), 43u, 2u, false).first()
                        windows.send(screenPort, incomplete)
                        assertEquals(ControlMessage.KeyframeRequest, tcp.receive())
                        assertTrue(firstDecoder.closed.get())
                        fragmentFrame(idr, 44u, 3u, true).forEach { windows.send(screenPort, it) }
                        val recovered = decoders.next()
                        recovered.pictures.next()
                        firstSurface.close()
                        assertTrue(recovered.closed.get())

                        attach().use {
                            val nonIdr = byteArrayOf(0, 0, 0, 1, 0x41, 0x7f)
                            fragmentFrame(nonIdr, 45u, 4u, false).forEach { windows.send(screenPort, it) }
                            fragmentFrame(idr, 46u, 5u, true).forEach { windows.send(screenPort, it) }
                            val afterSurface = decoders.next()
                            assertEquals(3L, afterSurface.pictures.next())
                            session.requestDirection(Direction.ANDROID_CAMERA)
                            var request = tcp.receive()
                            while (request is ControlMessage.Stats || request == ControlMessage.KeyframeRequest) {
                                request = tcp.receive()
                            }
                            assertEquals(camera, request)
                            tcp.stop(afterSurfaceChange = true)
                            assertTrue(afterSurface.closed.get())
                            assertPortReleased(screenPort)

                            val nextPort = tcp.start(camera, windows)
                            assertTrue(nextPort != cameraPort && nextPort != screenPort)
                            windows.send(nextPort, byteArrayOf(1))
                            val nextCamera = captures.next()
                            tcp.send(ControlMessage.Bye)
                            assertNull(tcp.receive())
                            assertTrue(nextCamera.closed.get())
                            assertPortReleased(nextPort)
                            while (events.next() != SessionEvent.PeerClosed) {
                                // Stream status and RTT events precede the terminal event.
                            }
                        }
                    }
                }
            } finally {
                session.disconnect()
                firstSurface.close()
            }
        }
    }

    private fun Socket.start(message: ControlMessage.StartStream, windows: DatagramSocket): Int {
        send(message)
        val port = (receive() as ControlMessage.UdpPort).port.toInt()
        send(ControlMessage.UdpPort(windows.localPort.toUShort()))
        // Ensure the TCP port exchange was handled before UDP is sent.
        send(ControlMessage.Ping(7u))
        assertEquals(ControlMessage.Pong(7u), receive())
        return port
    }

    private fun Socket.stop(afterSurfaceChange: Boolean = false) {
        send(ControlMessage.StopStream)
        var message = receive()
        while (message is ControlMessage.Stats || (afterSurfaceChange && message == ControlMessage.KeyframeRequest)) {
            message = receive()
        }
        assertEquals(ControlMessage.StopStream, message)
    }

    private fun Socket.send(message: ControlMessage) = writeControlFrame(getOutputStream(), message)

    private fun Socket.receive(): ControlMessage? {
        while (true) {
            val message = readControlFrame(getInputStream())
            if (message !is ControlMessage.Ping) return message
            send(ControlMessage.Pong(message.timestampUs))
        }
    }

    private fun udp() = DatagramSocket(InetSocketAddress(local, 0)).apply { soTimeout = 3_000 }

    private fun DatagramSocket.send(port: Int, bytes: ByteArray) {
        send(DatagramPacket(bytes, bytes.size, local, port))
    }

    private fun DatagramSocket.assertOpener(port: Int) {
        val packet = DatagramPacket(ByteArray(2), 2)
        receive(packet)
        assertEquals(InetSocketAddress(local, port), packet.socketAddress)
        assertArrayEquals(byteArrayOf(1), packet.data.copyOf(packet.length))
    }

    private fun assertPortReleased(port: Int) = DatagramSocket(InetSocketAddress(local, port)).close()

    private fun <T> LinkedBlockingQueue<T>.next(): T = checkNotNull(poll(3, TimeUnit.SECONDS)) { "Expected event" }

    private class FakeCamera : VideoCapture {
        val closed = AtomicBoolean()
        val keyframeRequests = LinkedBlockingQueue<Unit>()
        override fun requestIdr() { keyframeRequests.add(Unit) }
        override fun close() = closed.set(true)
    }

    private class FakeDecoder : ScreenDecoder {
        val pictures = LinkedBlockingQueue<Long>()
        val closed = AtomicBoolean()
        var outputReady = true
        private val events = LinkedBlockingQueue<DecodeEvent>()

        override fun submit(bytes: ByteArray, token: Long): Boolean {
            events.add(DecodeEvent.Decoded(token))
            events.add(DecodeEvent.Displayed(System.nanoTime()))
            pictures.add(token)
            return true
        }

        override fun takeEvents(): List<DecodeEvent> =
            if (outputReady) mutableListOf<DecodeEvent>().also { events.drainTo(it) } else emptyList()
        override fun close() = closed.set(true)
    }
}
