// Reads and writes v1 QR payloads and parses manual IPv4 addresses without DNS.
package io.github.krsticlazar.kryptstream.protocol

import java.net.Inet4Address
import java.net.InetAddress
import java.net.InetSocketAddress

private const val QR_PREFIX = "kryptstream://v1/"
private const val MAX_QR_SIZE = 1024

data class QrPayload(val port: Int, val addresses: List<Inet4Address>) {
    fun encode(): String {
        require(port in 1..65535) { "Port must be in 1 through 65535" }
        require(addresses.isNotEmpty()) { "Missing QR address" }
        val seen = mutableSetOf<Inet4Address>()
        return buildString {
            append(QR_PREFIX).append(port).append('/')
            for (address in addresses) {
                validateFirstOctet(address.address[0].toUByte().toInt())
                require(seen.add(address)) { "Duplicate QR address" }
                if (seen.size > 1) append(',')
                append(address.hostAddress)
                require(length <= MAX_QR_SIZE) { "QR payload exceeds 1024 bytes" }
            }
        }
    }

    companion object {
        fun decode(bytes: ByteArray): QrPayload {
            require(bytes.size <= MAX_QR_SIZE && bytes.all { it >= 0 }) {
                "QR payload must be ASCII and at most 1024 bytes"
            }
            return decode(bytes.toString(Charsets.US_ASCII))
        }

        fun decode(text: String): QrPayload {
            require(text.length <= MAX_QR_SIZE && text.all { it <= '\u007f' }) {
                "QR payload must be ASCII and at most 1024 bytes"
            }
            require(text.startsWith(QR_PREFIX)) { "Invalid v1 QR prefix" }
            val fields = text.removePrefix(QR_PREFIX).split('/', limit = 2)
            require(fields.size == 2) { "Missing QR address list" }
            val port = parseDecimal(fields[0], 1..65535)
            val addresses = fields[1].split(',').map(::parseAddress)
            require(addresses.toSet().size == addresses.size) { "Duplicate QR address" }
            return QrPayload(port, addresses)
        }
    }
}

fun parseManualAddress(text: String): InetSocketAddress {
    val fields = text.split(':', limit = 2)
    require(fields.size == 2) { "Expected an IPv4 address and port" }
    return InetSocketAddress(parseAddress(fields[0]), parseDecimal(fields[1], 1..65535))
}

private fun parseAddress(text: String): Inet4Address {
    val octets = text.split('.', limit = 5)
    require(octets.size == 4) { "Expected four IPv4 octets" }
    val address = ByteArray(4) { parseDecimal(octets[it], 0..255).toByte() }
    validateFirstOctet(address[0].toUByte().toInt())
    return InetAddress.getByAddress(address) as Inet4Address
}

private fun validateFirstOctet(first: Int) {
    require(first in 1..223 && first != 127) { "Invalid first IPv4 octet" }
}

private fun parseDecimal(text: String, range: IntRange): Int {
    require(text.isNotEmpty() && (text.length == 1 || text[0] != '0') && text.all { it in '0'..'9' }) {
        "Expected decimal digits without leading zeros"
    }
    val value = text.toIntOrNull()
    require(value != null && value in range) { "Decimal field is out of range" }
    return value
}
