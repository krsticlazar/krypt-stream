// Records sender events in whole one-second buckets anchored at UDP port exchange.
package io.github.krsticlazar.kryptstream.net

import io.github.krsticlazar.kryptstream.protocol.ControlMessage
import java.util.ArrayDeque

private const val SECOND_NS = 1_000_000_000L

internal class SenderStats(startedNs: Long) {
    private var deadline = startedNs + SECOND_NS
    private val complete = ArrayDeque<ControlMessage.Stats>()
    private var frames = 0u
    private var bytes = 0u
    private var drops = 0u
    private var width = 0.toUShort()
    private var height = 0.toUShort()

    fun size(now: Long, width: Int, height: Int) {
        roll(now)
        this.width = width.toUShort()
        this.height = height.toUShort()
    }

    fun sent(now: Long, length: Int) {
        roll(now)
        bytes = add(bytes, length.toUInt())
    }

    fun frame(now: Long) {
        roll(now)
        frames = add(frames, 1u)
    }

    fun drop(now: Long) {
        roll(now)
        drops = add(drops, 1u)
    }

    fun takeComplete(now: Long): List<ControlMessage.Stats> {
        roll(now)
        return complete.toList().also { complete.clear() }
    }

    private fun roll(now: Long) {
        while (now - deadline >= 0) {
            complete.add(ControlMessage.Stats(frames, bytes, drops, width, height))
            frames = 0u
            bytes = 0u
            drops = 0u
            deadline += SECOND_NS
        }
    }

    private fun add(value: UInt, delta: UInt): UInt = value + minOf(UInt.MAX_VALUE - value, delta)
}
