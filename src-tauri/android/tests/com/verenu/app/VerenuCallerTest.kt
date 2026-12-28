package com.verenu.app

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class VerenuCallerTest {
    private val first = byteArrayOf(1, 2, 3)
    private val second = byteArrayOf(4, 5, 6)

    @Test fun approvalDoesNotCarryOverToAnotherAppOrSigner() {
        val approved = VerenuCaller.digest("com.example.notes", listOf(first))
        assertTrue(approved!!.matches(Regex("[0-9a-f]{64}")))
        assertEquals(approved, VerenuCaller.digest("com.example.notes", listOf(first)))
        assertNotEquals(approved, VerenuCaller.digest("com.example.notes", listOf(second)))
        assertNotEquals(approved, VerenuCaller.digest("com.example.notes", listOf(first, second)))
        assertNotEquals(approved, VerenuCaller.digest("com.example.notes2", listOf(first)))
    }

    @Test fun signerOrderDoesNotMatter() {
        assertEquals(
            VerenuCaller.digest("com.example.notes", listOf(first, second)),
            VerenuCaller.digest("com.example.notes", listOf(second, first)),
        )
    }

    @Test fun anAppWithoutSignersHasNoIdentity() {
        assertNull(VerenuCaller.digest("com.example.notes", emptyList()))
        assertNull(VerenuCaller.digest("", listOf(first)))
    }
}
