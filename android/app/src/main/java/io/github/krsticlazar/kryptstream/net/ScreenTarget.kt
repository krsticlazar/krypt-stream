// Lets the UI attach or retire a decoder target while the session stays on its worker thread.
package io.github.krsticlazar.kryptstream.net

import io.github.krsticlazar.kryptstream.protocol.AvcConfig

internal typealias DecoderFactory = (AvcConfig) -> ScreenDecoder

internal interface ScreenDecoder : AutoCloseable {
    fun submit(bytes: ByteArray, token: Long): Boolean
    fun takeEvents(): List<DecodeEvent>
}

internal sealed interface DecodeEvent {
    data class Decoded(val token: Long) : DecodeEvent
    data class Displayed(val atNs: Long) : DecodeEvent
    data object Failed : DecodeEvent
}

internal class ScreenTarget {
    private var factory: DecoderFactory? = null
    private var active: ScreenDecoder? = null

    @Synchronized
    fun attach(newFactory: DecoderFactory): AutoCloseable {
        detach()
        factory = newFactory
        return AutoCloseable { synchronized(this) { if (factory === newFactory) detach() } }
    }

    private fun detach() {
        factory = null
        active?.let(::release)
    }

    @Synchronized
    fun open(config: AvcConfig): ScreenDecoder? {
        check(active == null)
        return factory?.invoke(config).also { active = it }
    }

    @Synchronized
    fun owns(decoder: ScreenDecoder): Boolean = active === decoder

    @Synchronized
    fun release(decoder: ScreenDecoder) {
        if (active === decoder) {
            active = null
            decoder.close()
        }
    }
}
