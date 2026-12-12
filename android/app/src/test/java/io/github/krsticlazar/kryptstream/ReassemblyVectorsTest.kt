// Replays each shared packet timeline and checks the exact ordered reassembly events.
package io.github.krsticlazar.kryptstream

import io.github.krsticlazar.kryptstream.net.DropReason
import io.github.krsticlazar.kryptstream.net.Reassembler
import io.github.krsticlazar.kryptstream.net.ReassemblyEvent
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Test
import org.junit.runner.RunWith
import org.junit.runners.Parameterized
import java.time.Duration

@RunWith(Parameterized::class)
class ReassemblyVectorsTest(
    private val name: String,
    private val packets: String,
    private val advanceTo: String,
    private val expected: String,
) {
    @Test
    fun matchesReassemblyVector() {
        val receiver = Reassembler()
        val events = mutableListOf<ReassemblyEvent>()
        for (packet in tokens(packets, ',')) {
            val (vector, time) = packet.split('@', limit = 2)
            events += receiver.receive(vectors.getValue(vector).bytes, Duration.ofMillis(time.toLong()))
        }
        receiver.expire(Duration.ofMillis(advanceTo.toLong()))?.let(events::add)
        val expectedEvents = tokens(expected, ' ')
        assertEquals(name, expectedEvents.size, events.size)
        for ((event, description) in events.zip(expectedEvents)) {
            val (action, counterText) = description.split('@', limit = 2)
            val counter = counterText.toULong()
            val (kind, value) = action.split('=', limit = 2)
            when (kind) {
                "frame" -> {
                    check(event is ReassemblyEvent.Completed) { "$name expected a completed frame, got $event" }
                    assertEquals(name, counter, event.counter)
                    assertArrayEquals(name, vectors.getValue(value).bytes, event.bytes)
                }
                "drop" -> assertEquals(
                    name, ReassemblyEvent.Dropped(counter, DropReason.valueOf(value.uppercase())), event,
                )
                else -> error("Unknown reassembly event $kind in $name")
            }
        }
    }

    companion object {
        private val vectors = wireVectors().associateBy { it.name }

        @JvmStatic
        @Parameterized.Parameters(name = "{0}")
        fun rows(): List<Array<String>> = fixtureRows("reassembly.tsv").map { it.toTypedArray() }
    }
}

private fun tokens(text: String, separator: Char): List<String> =
    if (text.isEmpty()) emptyList() else text.split(separator)
