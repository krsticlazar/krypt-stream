// Gates AVC decoding on an IDR and resets reference state on loss, failures, or surface changes.
package io.github.krsticlazar.kryptstream.net

import io.github.krsticlazar.kryptstream.protocol.AvcConfig
import io.github.krsticlazar.kryptstream.protocol.validateAccessUnit
import java.io.IOException

private const val REQUEST_INTERVAL_NS = 250_000_000L
private const val DECODE_TIMEOUT_NS = 1_000_000_000L
private const val MAX_PENDING_PICTURES = 8

internal class ScreenPlayback(
    private val target: ScreenTarget,
    private val stats: StreamStats,
    startedNs: Long,
) {
    private var decoder: ScreenDecoder? = null
    private var config: AvcConfig? = null
    private var token = 0L
    private val pending = linkedMapOf<Long, Long>()
    private var waitingForIdr = true
    private var requestAt = startedNs + REQUEST_INTERVAL_NS
    private var lastRequest: Long? = null

    fun requestDue(now: Long): Boolean = waitingForIdr && now - requestAt >= 0 &&
        (lastRequest?.let { now - it >= REQUEST_INTERVAL_NS } != false)

    fun requested(now: Long) {
        lastRequest = now
        requestAt = now + REQUEST_INTERVAL_NS
    }

    fun poll(now: Long) {
        val current = decoder ?: return
        val failed = drain(current, now)
        val oldest = pending.values.firstOrNull()
        if (!target.owns(current) || failed || (oldest != null && now - oldest >= DECODE_TIMEOUT_NS)) {
            lost(now, 0u)
        }
    }

    fun picture(frame: ReassemblyEvent.Completed, now: Long) {
        poll(now)
        // A submitted IDR can be followed by dependent pictures while output is pending.
        if (waitingForIdr && pending.isEmpty() && !frame.isIdr) {
            stats.drop(now)
            return
        }
        try {
            var bytes = frame.bytes
            if (frame.isIdr) {
                val incoming = AvcConfig.fromIdr(bytes)
                if (config?.matches(incoming) == false) lost(now, 0u)
                if (decoder == null) {
                    decoder = target.open(incoming)
                    if (decoder != null) config = incoming
                }
                bytes = incoming.pictureBytes(bytes)
            } else {
                validateAccessUnit(bytes, false)
            }

            val current = decoder
            if (current == null) {
                stats.drop(now)
                return
            }
            val next = ++token
            if (pending.size >= MAX_PENDING_PICTURES || !current.submit(bytes, next)) {
                lost(now, 1u)
                return
            }
            pending[next] = now
        } catch (_: IllegalArgumentException) {
            lost(now, 1u)
        } catch (_: IllegalStateException) {
            lost(now, 1u)
        } catch (_: IOException) {
            lost(now, 1u)
        }
    }

    fun lost(now: Long, count: ULong) {
        requestAt = now
        decoder?.let { current ->
            target.release(current)
            drain(current, now)
        }
        waitingForIdr = true
        stats.drop(now, count)
        stats.drop(now, pending.size.toULong())
        pending.clear()
        decoder = null
        config = null
    }

    fun close(now: Long) = lost(now, 0u)

    private fun drain(current: ScreenDecoder, now: Long): Boolean {
        var failed = false
        for (event in current.takeEvents()) {
            when (event) {
                is DecodeEvent.Decoded -> if (pending.remove(event.token) != null) {
                    waitingForIdr = false
                    config?.let { stats.size(now, it.width, it.height) }
                }
                is DecodeEvent.Displayed -> stats.frame(event.atNs)
                DecodeEvent.Failed -> failed = true
            }
        }
        return failed
    }
}
