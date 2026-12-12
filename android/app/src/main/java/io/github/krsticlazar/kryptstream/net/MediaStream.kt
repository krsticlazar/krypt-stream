// Defines the media lifecycle driven by the TCP control worker.
package io.github.krsticlazar.kryptstream.net

import io.github.krsticlazar.kryptstream.protocol.ControlMessage
import java.net.InetSocketAddress

internal interface MediaStream : AutoCloseable {
    val localPort: Int
    val exchangeComplete: Boolean
    fun agree(endpoint: InetSocketAddress)
    fun poll(send: (ControlMessage) -> Unit)
    fun close(send: ((ControlMessage) -> Unit)?)
    override fun close() = close(null)
}
