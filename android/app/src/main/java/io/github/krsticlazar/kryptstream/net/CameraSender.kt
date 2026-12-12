// Opens the receiver's UDP return path and sends encoded pictures with per-stream statistics.
package io.github.krsticlazar.kryptstream.net

import io.github.krsticlazar.kryptstream.protocol.AvcPicture
import io.github.krsticlazar.kryptstream.protocol.ControlMessage
import io.github.krsticlazar.kryptstream.protocol.MEDIA_RECEIVE_BUFFER_SIZE
import io.github.krsticlazar.kryptstream.protocol.PROTOCOL_VERSION
import java.io.IOException
import java.net.InetSocketAddress
import java.net.SocketTimeoutException
import java.nio.ByteBuffer
import java.nio.channels.DatagramChannel

private const val TIMEOUT_NS = 5_000_000_000L
private const val KEYFRAME_INTERVAL_NS = 250_000_000L

internal class CameraSender(
    private val socket: DatagramChannel,
    private val sequence: FrameSequence,
    private val factory: CaptureFactory,
    private val exchangeDeadline: Long,
) : CaptureOutput, MediaStream {
    private val lock = Any()
    private val opening = ByteBuffer.allocate(MEDIA_RECEIVE_BUFFER_SIZE)
    private var peer: InetSocketAddress? = null
    private var pathDeadline = 0L
    private var capture: VideoCapture? = null
    private var pathOpen = false
    private var waitingForIdr = true
    private var pendingIdr = false
    private var lastRequestNs: Long? = null
    private var stats: StreamStats? = null
    private var failure: Exception? = null
    private var closed = false

    override val localPort: Int get() = (socket.localAddress as InetSocketAddress).port
    override val exchangeComplete: Boolean get() = peer != null

    override fun agree(endpoint: InetSocketAddress) {
        // Discard anything queued before negotiation. The receiver retries its opener.
        do {
            checkExchangeDeadline(System.nanoTime())
            opening.clear()
        } while (socket.receive(opening) != null)
        val now = System.nanoTime()
        checkExchangeDeadline(now)
        peer = endpoint
        pathDeadline = now + TIMEOUT_NS
        stats = StreamStats(now)
    }

    fun requestIdr() {
        synchronized(lock) { pendingIdr = true }
    }

    override fun poll(send: (ControlMessage) -> Unit) {
        val endpoint = peer
        if (endpoint == null) {
            checkExchangeDeadline(System.nanoTime())
            return
        }
        if (!pathOpen && receiveOpening(endpoint)) {
            socket.configureBlocking(true)
            pathOpen = true
            capture = try {
                factory(this)
            } catch (error: RuntimeException) {
                throw IOException(error.message ?: "Could not start camera capture", error)
            }
        }

        val buckets = synchronized(lock) {
            failure?.let { throw IOException(it.message ?: "Camera stream failed", it) }
            val now = System.nanoTime()
            val currentCapture = capture
            if (currentCapture != null && pendingIdr &&
                (lastRequestNs?.let { now - it >= KEYFRAME_INTERVAL_NS } != false)
            ) {
                currentCapture.requestIdr()
                pendingIdr = false
                lastRequestNs = System.nanoTime()
            }
            stats!!.takeComplete(now)
        }
        buckets.forEach(send)
    }

    private fun checkExchangeDeadline(now: Long) {
        if (now - exchangeDeadline >= 0) throw SocketTimeoutException("UDP port exchange timed out")
    }

    private fun receiveOpening(endpoint: InetSocketAddress): Boolean {
        repeat(32) {
            opening.clear()
            val source = socket.receive(opening)
            if (System.nanoTime() - pathDeadline >= 0) {
                throw SocketTimeoutException("UDP path opening timed out")
            }
            if (source == null) return false
            if (source == endpoint && opening.position() == 1 && opening.get(0) == PROTOCOL_VERSION.toByte()) {
                return true
            }
        }
        return false
    }

    override fun size(width: Int, height: Int) {
        synchronized(lock) {
            if (!closed) stats!!.size(System.nanoTime(), width, height)
        }
    }

    override fun picture(picture: AvcPicture, presentationUs: Long) {
        try {
            val (counter, timestamp) = synchronized(lock) {
                if (closed || failure != null) return
                if (waitingForIdr && !picture.isIdr) {
                    stats!!.drop(System.nanoTime())
                    return
                }
                val selection = sequence.select(presentationUs)
                if (picture.bytes.size !in 1..MAX_FRAME_SIZE) {
                    dropPicture()
                    return
                }
                selection
            }
            val endpoint = checkNotNull(peer)
            // Leave the lock free so control can close the socket during a blocking send.
            for (packet in fragmentFrame(picture.bytes, counter, timestamp, picture.isIdr)) {
                if (socket.send(ByteBuffer.wrap(packet), endpoint) != packet.size) {
                    dropped()
                    return
                }
                synchronized(lock) {
                    if (closed) return
                    stats!!.bytes(System.nanoTime(), packet.size)
                }
            }
            synchronized(lock) {
                if (closed) return
                stats!!.frame(System.nanoTime())
                if (picture.isIdr) {
                    waitingForIdr = false
                    pendingIdr = false
                }
            }
        } catch (error: IOException) {
            synchronized(lock) {
                if (!closed) {
                    dropPicture()
                    if (failure == null) failure = error
                }
            }
        }
    }

    override fun dropped() {
        synchronized(lock) { if (!closed) dropPicture() }
    }

    private fun dropPicture() {
        stats!!.drop(System.nanoTime())
        waitingForIdr = true
        pendingIdr = true
    }

    override fun failed(error: Exception) {
        synchronized(lock) {
            if (!closed && failure == null) failure = error
        }
    }

    override fun close(send: ((ControlMessage) -> Unit)?) {
        val complete = synchronized(lock) {
            if (closed) return
            closed = true
            stats?.takeComplete(System.nanoTime()).orEmpty()
        }
        try {
            socket.close()
        } finally {
            capture?.close()
        }
        if (send != null) complete.forEach(send)
    }
}
