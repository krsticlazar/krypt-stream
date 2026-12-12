// Verifies that the local JUnit runner executes a Kotlin test on the JVM.
package io.github.krsticlazar.kryptstream

import org.junit.Assert.assertEquals
import org.junit.Test

class LocalUnitTest {
    @Test
    fun kotlinRunsOnTheJvm() {
        assertEquals(4, 2 + 2)
    }
}
