// Exercises the Android session over real loopback TCP with a fake Windows peer.
package io.github.krsticlazar.kryptstream

import io.github.krsticlazar.kryptstream.net.AndroidSession
import io.github.krsticlazar.kryptstream.net.SessionEvent
import io.github.krsticlazar.kryptstream.net.readControlFrame
import io.github.krsticlazar.kryptstream.net.writeControlFrame
import io.github.krsticlazar.kryptstream.protocol.ControlMessage
import io.github.krsticlazar.kryptstream.protocol.Role
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.net.InetAddress
import java.net.InetSocketAddress
import java.net.ServerSocket
import java.net.Socket
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit

class AndroidSessionTest {
    @Test
    fun triesCandidatesUntilWindowsHelloAndMeasuresRttBeforeSendingBye() {
        fakeServer().use { wrongRole ->
            fakeServer().use { windows ->
                val closedAddress = fakeServer().use { endpoint(it) }
                val events = LinkedBlockingQueue<SessionEvent>()
                val session = AndroidSession.start(
                    listOf(closedAddress, endpoint(wrongRole), endpoint(windows)),
                    events::add,
                )
                try {
                    wrongRole.accept().use { socket ->
                        assertEquals(ControlMessage.Hello(Role.ANDROID), socket.readFrame())
                        socket.send(ControlMessage.Hello(Role.ANDROID))
                        assertNull(socket.readFrame())
                    }
                    windows.accept().use { socket ->
                        socket.sayHello()
                        assertEquals(SessionEvent.Paired(endpoint(windows)), events.next())
                        socket.send(ControlMessage.Ping(ULong.MAX_VALUE))
                        assertEquals(ControlMessage.Pong(ULong.MAX_VALUE), socket.readFrame())

                        val first = socket.readFrame() as ControlMessage.Ping
                        val latest = socket.readFrame() as ControlMessage.Ping
                        assertTrue(latest.timestampUs > first.timestampUs)
                        socket.send(ControlMessage.Pong(first.timestampUs))
                        socket.send(ControlMessage.Pong(latest.timestampUs))
                        val rtt = events.next() as SessionEvent.RoundTrip
                        assertTrue(rtt.microseconds in 0L..999_999L)

                        session.disconnect()
                        assertEquals(ControlMessage.Bye, socket.readFrame())
                        assertNull(socket.readFrame())
                        assertEquals(SessionEvent.Disconnected, events.next())
                    }
                } finally {
                    session.disconnect()
                }
            }
        }
    }

    @Test
    fun peerByeEndsTheSession() = withPairedPeer { socket, events ->
        socket.send(ControlMessage.Bye)
        assertEquals(SessionEvent.PeerClosed, events.next())
        assertNull(socket.readFrame())
    }

    @Test
    fun cleanEofEndsTheSession() = withPairedPeer { socket, events ->
        socket.shutdownOutput()
        assertEquals(SessionEvent.PeerClosed, events.next())
    }

    @Test
    fun helloTimeoutClosesTheSocketAndReportsTheFailure() {
        fakeServer().use { server ->
            val events = LinkedBlockingQueue<SessionEvent>()
            val session = AndroidSession.start(listOf(endpoint(server)), events::add)
            try {
                server.accept().use { socket ->
                    assertEquals(ControlMessage.Hello(Role.ANDROID), socket.readFrame())
                    assertNull(socket.readFrame())
                    val error = events.next() as SessionEvent.Failed
                    assertTrue(error.reason.contains("Windows HELLO timed out"))
                }
            } finally {
                session.disconnect()
            }
        }
    }

    @Test
    fun truncatedFrameReportsAProtocolError() = withPairedPeer { socket, events ->
        socket.getOutputStream().write(byteArrayOf(0, 0, 0, 9, 5))
        socket.shutdownOutput()
        val error = events.next() as SessionEvent.Failed
        assertTrue(error.reason.contains("Peer closed during a control frame"))
    }

    @Test
    fun stalledFrameTimesOutWhileHeartbeatContinues() = withPairedPeer { socket, events ->
        socket.getOutputStream().write(0)
        repeat(4) { assertTrue(socket.readFrame() is ControlMessage.Ping) }
        val error = events.next() as SessionEvent.Failed
        assertTrue(error.reason.contains("Control frame timed out"))
        assertNull(socket.readFrame())
    }

    private fun withPairedPeer(block: (Socket, LinkedBlockingQueue<SessionEvent>) -> Unit) {
        fakeServer().use { server ->
            val events = LinkedBlockingQueue<SessionEvent>()
            val session = AndroidSession.start(listOf(endpoint(server)), events::add)
            try {
                server.accept().use { socket ->
                    socket.sayHello()
                    assertEquals(SessionEvent.Paired(endpoint(server)), events.next())
                    block(socket, events)
                }
            } finally {
                session.disconnect()
            }
        }
    }

    private fun fakeServer() = ServerSocket(0, 1, InetAddress.getByName("127.0.0.1")).apply {
        soTimeout = 7_000
    }

    private fun endpoint(server: ServerSocket) = server.localSocketAddress as InetSocketAddress

    private fun Socket.readFrame(): ControlMessage? {
        soTimeout = 7_000
        return readControlFrame(getInputStream())
    }

    private fun Socket.send(message: ControlMessage) = writeControlFrame(getOutputStream(), message)

    private fun Socket.sayHello() {
        assertEquals(ControlMessage.Hello(Role.ANDROID), readFrame())
        send(ControlMessage.Hello(Role.WINDOWS))
    }

    private fun LinkedBlockingQueue<SessionEvent>.next(): SessionEvent =
        checkNotNull(poll(7, TimeUnit.SECONDS)) { "No session event" }
}
