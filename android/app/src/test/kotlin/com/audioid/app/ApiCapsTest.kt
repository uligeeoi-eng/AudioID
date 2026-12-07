package com.audioid.app

import com.audioid.app.system.ApiCapsValues
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class ApiCapsTest {
    @Test fun android9() {
        val c = ApiCapsValues(28)
        assertEquals(128, c.persistLimit); assertEquals(96, c.persistSafe)
        assertFalse(c.hasThermalApi); assertFalse(c.hasClientSilenced); assertFalse(c.hasExitInfo); assertFalse(c.needsNotifPermission)
    }

    @Test fun android10() {
        val c = ApiCapsValues(29)
        assertEquals(128, c.persistLimit); assertEquals(96, c.persistSafe)
        assertTrue(c.hasThermalApi); assertTrue(c.hasClientSilenced); assertFalse(c.hasExitInfo); assertFalse(c.needsNotifPermission)
    }

    @Test fun android11And12() {
        for (sdk in listOf(30, 31)) {
            val c = ApiCapsValues(sdk)
            assertEquals(512, c.persistLimit); assertEquals(480, c.persistSafe)
            assertTrue(c.hasThermalApi); assertTrue(c.hasClientSilenced); assertTrue(c.hasExitInfo); assertFalse(c.needsNotifPermission)
        }
    }

    @Test fun android13AndNewer() {
        for (sdk in listOf(33, 34, 35, 36)) {
            val c = ApiCapsValues(sdk)
            assertEquals(512, c.persistLimit); assertEquals(480, c.persistSafe)
            assertTrue(c.hasThermalApi); assertTrue(c.hasClientSilenced); assertTrue(c.hasExitInfo); assertTrue(c.needsNotifPermission)
        }
    }
}
