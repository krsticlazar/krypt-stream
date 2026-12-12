// Joins fragments for one stream and reports completed frames, drops and gaps.
// Call from one thread with monotonic arrival times, and expire during idle periods.
package io.github.krsticlazar.kryptstream.net

import io.github.krsticlazar.kryptstream.protocol.MediaDatagram
import io.github.krsticlazar.kryptstream.protocol.MediaHeader
import java.time.Duration

private val FRAME_TIMEOUT = Duration.ofMillis(100)

enum class DropReason { TIMEOUT, SUPERSEDED, METADATA, DUPLICATE }

sealed interface ReassemblyEvent {
    data class Completed(
        val counter: ULong,
        val timestampUs: ULong,
        val isIdr: Boolean,
        val bytes: ByteArray,
    ) : ReassemblyEvent

    data class Dropped(val counter: ULong, val reason: DropReason) : ReassemblyEvent
    data class Gap(val firstMissing: ULong, val count: ULong) : ReassemblyEvent
}

class Reassembler {
    private class PendingFrame(val header: MediaHeader, val deadline: Duration) {
        val fragments = arrayOfNulls<ByteArray>(header.fragCount)
        var remaining = header.fragCount
    }

    private var latest: ULong? = null
    private var pending: PendingFrame? = null

    val deadline: Duration? get() = pending?.deadline

    fun expire(now: Duration): ReassemblyEvent.Dropped? {
        val due = deadline ?: return null
        return if (now >= due) dropPending(DropReason.TIMEOUT) else null
    }

    // Pass only packets from the agreed socket and peer.
    fun receive(bytes: ByteArray, now: Duration): List<ReassemblyEvent> {
        val packet = try {
            MediaDatagram.decode(bytes)
        } catch (_: IllegalArgumentException) {
            return listOfNotNull(expire(now))
        }
        return receive(packet, now)
    }

    internal fun receive(packet: MediaDatagram, now: Duration): List<ReassemblyEvent> {
        val events = mutableListOf<ReassemblyEvent>()
        expire(now)?.let(events::add)
        val (header, payload) = packet
        val counter = header.frameCounter
        val previous = latest
        if (previous != null) {
            if (counter < previous || (counter == previous && pending == null)) return events
            if (counter > previous) {
                dropPending(DropReason.SUPERSEDED)?.let(events::add)
                val missing = counter - previous - 1u
                if (missing > 0u) events.add(ReassemblyEvent.Gap(previous + 1u, missing))
            }
        }

        latest = counter
        val frame = pending ?: PendingFrame(header, now.plus(FRAME_TIMEOUT)).also { pending = it }
        if (header.fragCount != frame.header.fragCount || header.timestampUs != frame.header.timestampUs ||
            header.flags != frame.header.flags
        ) {
            events.add(checkNotNull(dropPending(DropReason.METADATA)))
            return events
        }

        val stored = frame.fragments[header.fragIndex]
        if (stored != null) {
            if (!stored.contentEquals(payload)) events.add(checkNotNull(dropPending(DropReason.DUPLICATE)))
            return events
        }

        frame.fragments[header.fragIndex] = payload
        frame.remaining--
        if (frame.remaining == 0) {
            val joined = ByteArray(frame.fragments.sumOf { checkNotNull(it).size })
            var offset = 0
            for (slot in frame.fragments) {
                val fragment = checkNotNull(slot)
                fragment.copyInto(joined, offset)
                offset += fragment.size
            }
            pending = null
            events.add(ReassemblyEvent.Completed(counter, header.timestampUs, header.isIdr, joined))
        }
        return events
    }

    private fun dropPending(reason: DropReason): ReassemblyEvent.Dropped? {
        val counter = pending?.header?.frameCounter ?: return null
        pending = null
        return ReassemblyEvent.Dropped(counter, reason)
    }
}
