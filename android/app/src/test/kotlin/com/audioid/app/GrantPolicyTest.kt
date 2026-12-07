package com.audioid.app

import com.audioid.app.saf.GrantPolicy
import com.audioid.app.saf.StagingBudget
import com.audioid.app.system.ApiCapsValues
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class GrantPolicyTest {
    private val gb = 1024L * 1024 * 1024

    @Test fun api30Boundary479Persists480Stages() {
        val safe = ApiCapsValues(30).persistSafe
        assertEquals(GrantPolicy.Decision.PERSIST, GrantPolicy(safe, 479).decideFile())
        assertEquals(GrantPolicy.Decision.STAGE, GrantPolicy(safe, 480).decideFile())
    }

    @Test fun api28And29Boundary95Persists96Stages() {
        for (sdk in listOf(28, 29)) {
            val safe = ApiCapsValues(sdk).persistSafe
            assertEquals(GrantPolicy.Decision.PERSIST, GrantPolicy(safe, 95).decideFile())
            assertEquals(GrantPolicy.Decision.STAGE, GrantPolicy(safe, 96).decideFile())
        }
    }

    @Test fun countingPersistedGrantsMovesTheBoundary() {
        val p = GrantPolicy(persistSafe = 96, initiallyPersisted = 94)
        assertEquals(GrantPolicy.Decision.PERSIST, p.decideFile()); p.onPersisted()
        assertEquals(GrantPolicy.Decision.PERSIST, p.decideFile()); p.onPersisted()
        assertEquals(GrantPolicy.Decision.STAGE, p.decideFile())
        assertEquals(96, p.persisted)
    }

    @Test fun stagingBudgetIsMinOfThirdOfFreeSpaceAnd3Gb() {
        assertEquals(2 * gb, StagingBudget(freeBytes = 6 * gb, alreadyUsedBytes = 0).limitBytes)
        assertEquals(3 * gb, StagingBudget(freeBytes = 30 * gb, alreadyUsedBytes = 0).limitBytes)
    }

    @Test fun stagingBudgetCountsWhatIsAlreadyStaged() {
        val b = StagingBudget(freeBytes = 9 * gb, alreadyUsedBytes = 2 * gb)   // limit 3 GB, 1 GB left
        assertTrue(b.tryReserve(gb))
        assertFalse(b.tryReserve(1))
        b.release(100)
        assertTrue(b.tryReserve(100))
    }

    @Test fun failedReservationChangesNothing() {
        val b = StagingBudget(freeBytes = 3 * gb, alreadyUsedBytes = 0)   // limit 1 GB
        assertFalse(b.tryReserve(2 * gb))
        assertTrue(b.tryReserve(gb))
    }
}
