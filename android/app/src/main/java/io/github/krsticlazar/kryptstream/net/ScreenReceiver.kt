// Opens the screen stream's UDP path, filters endpoints and feeds reassembled frames to playback.
package io.github.krsticlazar.kryptstream.net

import android.os.Build
import android.util.Log
import io.github.krsticlazar.kryptstream.protocol.ControlMessage
import io.github.krsticlazar.kryptstream.protocol.MediaDatagram
import io.github.krsticlazar.kryptstream.protocol.encodePathOpen
import java.io.IOException
import java.net.InetSocketAddress
import java.net.SocketTimeoutException
import java.net.StandardSocketOptions
import java.nio.ByteBuffer
import java.nio.channels.DatagramChannel
import java.time.Duration

private const val PATH_RETRY_NS = 250_000_000L
private const val TIMEOUT_NS = 5_000_000_000L

internal class ScreenReceiver(
    private val socket: DatagramChannel,
    private val target: ScreenTarget,
    private val exchangeDeadline: Long,
) : MediaStream {
    // A full UDP payload fits, including malformed packets whose bytes still count.
    private val buffer = ByteBuffer.allocate(65_536)
    private val opener = encodePathOpen()
    private val reassembler = Reassembler()
    private var peer: InetSocketAddress? = null
    private var started = 0L
    private var nextOpen = 0L
    private var pathOpen = false
    private lateinit var stats: StreamStats
    private lateinit var playback: ScreenPlayback

    init {
        // The mockable Android jar used by local unit tests has SDK_INT set to zero.
        if (Build.VERSION.SDK_INT != 0) {
            try {
                val bytes = socket.getOption(StandardSocketOptions.SO_RCVBUF)
                Log.i("KryptStreamProbe", "Screen receiver SO_RCVBUF=$bytes bytes")
            } catch (_: IOException) {
                Log.i("KryptStreamProbe", "Screen receiver SO_RCVBUF unavailable")
            }
        }
    }

    override val localPort: Int get() = (socket.localAddress as InetSocketAddress).port
    override val exchangeComplete: Boolean get() = peer != null

    override fun agree(endpoint: InetSocketAddress) {
        do {
            checkExchangeDeadline()
            buffer.clear()
        } while (socket.receive(buffer) != null)
        checkExchangeDeadline()
        started = System.nanoTime()
        nextOpen = started
        stats = StreamStats(started)
        playback = ScreenPlayback(target, stats, started)
        peer = endpoint
        openPath(endpoint, started)
    }

    override fun poll(send: (ControlMessage) -> Unit) {
        val endpoint = peer
        if (endpoint == null) {
            checkExchangeDeadline()
            return
        }
        // Bound the batch so a busy socket cannot starve control reads.
        var remaining = 64
        while (remaining-- > 0 && receive(endpoint)) {
            requestIfDue(send)
        }
        val now = System.nanoTime()
        playback.poll(now)
        reassembler.expire(Duration.ofNanos(now - started))?.let { playback.lost(now, 1u) }
        requestIfDue(send)
        if (!pathOpen) {
            checkPathDeadline(now)
            if (now - nextOpen >= 0) openPath(endpoint, now)
        }
        stats.takeComplete(now).forEach(send)
    }

    private fun receive(endpoint: InetSocketAddress): Boolean {
        buffer.clear()
        val address = socket.receive(buffer) ?: return false
        val now = System.nanoTime()
        if (address != endpoint) return true
        val length = buffer.position()
        if (length == opener.size && buffer.get(0) == opener[0]) return true
        stats.bytes(now, length)
        val packet = try {
            MediaDatagram.decode(buffer.array().copyOf(length))
        } catch (_: IllegalArgumentException) {
            return true
        }
        if (!pathOpen) {
            checkPathDeadline(now)
            pathOpen = true
        }
        for (event in reassembler.receive(packet, Duration.ofNanos(now - started))) {
            when (event) {
                is ReassemblyEvent.Completed -> playback.picture(event, now)
                is ReassemblyEvent.Dropped -> playback.lost(now, 1u)
                is ReassemblyEvent.Gap -> playback.lost(now, event.count)
            }
        }
        return true
    }

    private fun requestIfDue(send: (ControlMessage) -> Unit) {
        val now = System.nanoTime()
        if (playback.requestDue(now)) {
            send(ControlMessage.KeyframeRequest)
            playback.requested(System.nanoTime())
        }
    }

    private fun openPath(endpoint: InetSocketAddress, now: Long) {
        if (socket.send(ByteBuffer.wrap(opener), endpoint) == opener.size) nextOpen = now + PATH_RETRY_NS
    }

    private fun checkPathDeadline(now: Long) {
        if (now - started >= TIMEOUT_NS) throw SocketTimeoutException("No valid UDP media after port exchange")
    }

    private fun checkExchangeDeadline() {
        if (System.nanoTime() - exchangeDeadline >= 0) throw SocketTimeoutException("UDP port exchange timed out")
    }

    override fun close(send: ((ControlMessage) -> Unit)?) {
        try {
            socket.close()
        } finally {
            if (exchangeComplete) playback.close(System.nanoTime())
        }
        if (send != null && exchangeComplete) stats.takeComplete(System.nanoTime()).forEach(send)
    }
}
