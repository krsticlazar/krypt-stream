// Loads shared protocol fixtures directly from the checkout for the JVM tests.
package io.github.krsticlazar.kryptstream

import java.io.File

internal data class WireVector(val kind: String, val name: String, val bytes: ByteArray, val expected: String)

internal fun fixtureRows(name: String): List<List<String>> {
    val workingDirectory = File(checkNotNull(System.getProperty("user.dir"))).absoluteFile
    val directory = generateSequence(workingDirectory) { it.parentFile }
        .map { it.resolve("testdata/protocol_v1") }
        .first { it.isDirectory }
    return directory.resolve(name).readLines(Charsets.US_ASCII).drop(1).map { line ->
        line.split('\t').also { check(it.size == 4) { "Invalid row in $name: $line" } }
    }
}

internal fun wireVectors(): List<WireVector> = fixtureRows("vectors.tsv").map { (kind, name, hex, expected) ->
    WireVector(kind, name, hexBytes(hex), expected)
}

internal fun hexBytes(hex: String): ByteArray {
    check(hex.length % 2 == 0)
    return ByteArray(hex.length / 2) { index ->
        hex.substring(index * 2, index * 2 + 2).toInt(16).toByte()
    }
}
