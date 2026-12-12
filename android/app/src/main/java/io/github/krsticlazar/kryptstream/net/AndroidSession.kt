// Tries pairing candidates in order and reports control session events from one worker thread.
package io.github.krsticlazar.kryptstream.net

import io.github.krsticlazar.kryptstream.protocol.ControlMessage
import io.github.krsticlazar.kryptstream.protocol.Direction
import io.github.krsticlazar.kryptstream.protocol.Role
import java.io.IOException
import java.net.InetSocketAddress
import java.net.Proxy
import java.net.Socket
import java.util.concurrent.atomic.AtomicReference
import kotlin.concurrent.thread

internal const val CONTROL_TIMEOUT_MS = 5_000

sealed interface SessionEvent {
    data class Paired(val peer: InetSocketAddress) : SessionEvent
    data class RoundTrip(val microseconds: Long) : SessionEvent
    data class StreamChanged(val direction: Direction?, val ready: Boolean) : SessionEvent
    data object PeerClosed : SessionEvent
    data object Disconnected : SessionEvent
    data class Failed(val reason: String) : SessionEvent
}

class AndroidSession private constructor(
    private val candidates: List<InetSocketAddress>,
    private val factory: CaptureFactory,
    private val target: ScreenTarget,
    private val onEvent: (SessionEvent) -> Unit,
) {
    private val connectLock = Any()
    private val request = AtomicReference<Direction?>()
    private var connectingSocket: Socket? = null
    @Volatile private var disconnectRequested = false

    fun requestDirection(direction: Direction) {
        request.set(direction)
    }

    fun disconnect() {
        synchronized(connectLock) {
            disconnectRequested = true
            connectingSocket?.close()
        }
    }

    private fun run() {
        var lastFailure = "No Windows address"
        for (peer in candidates) {
            if (disconnectRequested) break
            var paired = false
            try {
                Socket(Proxy.NO_PROXY).use { socket ->
                    connect(socket, peer)
                    val control = SessionControl(socket) { disconnectRequested }
                    control.send(ControlMessage.Hello(Role.ANDROID))
                    if (control.receive() != ControlMessage.Hello(Role.WINDOWS)) {
                        throw IOException("Expected Windows HELLO")
                    }
                    paired = true
                    try {
                        control.run(peer, factory, target, { request.getAndSet(null) }, onEvent)
                    } finally {
                        if (disconnectRequested) {
                            try {
                                control.send(ControlMessage.Bye)
                            } catch (_: IOException) {
                                // The peer may have closed before we could send BYE.
                            }
                        }
                    }
                }
                finish(SessionEvent.PeerClosed)
                return
            } catch (error: IOException) {
                lastFailure = "${peer.address.hostAddress}:${peer.port}: ${error.message ?: "Network error"}"
                if (paired) {
                    finish(SessionEvent.Failed(lastFailure))
                    return
                }
            }
        }
        finish(SessionEvent.Failed(lastFailure))
    }

    private fun connect(socket: Socket, peer: InetSocketAddress) {
        synchronized(connectLock) {
            if (disconnectRequested) throw IOException("Connection cancelled")
            connectingSocket = socket
        }
        try {
            socket.connect(peer, CONTROL_TIMEOUT_MS)
        } finally {
            synchronized(connectLock) { connectingSocket = null }
        }
    }

    private fun finish(event: SessionEvent) {
        onEvent(if (disconnectRequested) SessionEvent.Disconnected else event)
    }

    companion object {
        internal fun start(
            candidates: List<InetSocketAddress>,
            factory: CaptureFactory,
            target: ScreenTarget = ScreenTarget(),
            onEvent: (SessionEvent) -> Unit,
        ): AndroidSession {
            val session = AndroidSession(candidates.toList(), factory, target, onEvent)
            thread(name = "control-session") { session.run() }
            return session
        }

        fun start(candidates: List<InetSocketAddress>, onEvent: (SessionEvent) -> Unit): AndroidSession =
            start(candidates, factory = { throw IOException("Camera capture is unavailable") }, onEvent = onEvent)
    }
}
