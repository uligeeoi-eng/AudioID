package com.audioid.app

import com.audioid.app.api.CoreResult
import com.audioid.app.shell.Protocol
import com.audioid.app.testutil.errEnvelope
import com.audioid.app.testutil.okEnvelope
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class ProtocolTest {
    @Test fun requestEnvelope() {
        val o = JSONObject(Protocol.buildRequest(7, "settings.get", JSONObject().put("k", 1)))
        assertEquals(1, o.getInt("v")); assertEquals(7L, o.getLong("id")); assertEquals("settings.get", o.getString("cmd"))
        assertEquals(1, o.getJSONObject("args").getInt("k"))
    }

    @Test fun okResponse() {
        val r = Protocol.parseResponse(okEnvelope(3, JSONObject().put("a", 2)), 3)
        assertEquals(2, (r as CoreResult.Ok).data.getInt("a"))
    }

    @Test fun errorResponseKeepsFields() {
        val r = Protocol.parseResponse(errEnvelope(3, "E_BUSY", retryable = true), 3) as CoreResult.Err
        assertEquals("E_BUSY", r.code); assertTrue(r.retryable)
    }

    @Test fun malformedResponsesBecomeInternalError() {
        val bad = listOf(
            "not json", "{}", """{"v":1,"id":3}""", okEnvelope(4), // id mismatch
            """{"v":1,"id":3,"ok":false,"error":{}}""",             // error without code
        )
        for (raw in bad) {
            val r = Protocol.parseResponse(raw, 3)
            assertTrue(raw, r is CoreResult.Err && r.code == Protocol.E_INTERNAL)
        }
    }

    @Test fun commandGroupsDoNotOverlap() {
        val groups = listOf(Protocol.LOCAL, Protocol.PASSTHROUGH, Protocol.AUGMENTED, Protocol.ANDROID_STEP)
        assertEquals(groups.sumOf { it.size }, groups.flatten().toSet().size)
        assertTrue((Protocol.UI_COMMANDS intersect Protocol.INTERNAL).isEmpty())
    }

    @Test fun timeoutPolicy() {
        for (c in listOf("listen.start", "library.pick", "library.remove", "library.scan_sources", "library.scan_duplicates",
            "collection.delete", "index.rebuild", "backup.export", "backup.import", "pack.export", "pack.import", "diag.export_logs")) {
            assertTrue(c, Protocol.isLong(c)); assertTrue(c, Protocol.hasNoTimeout(c))
        }
        assertFalse(Protocol.isLong("settings.get")); assertFalse(Protocol.hasNoTimeout("settings.get"))
        assertTrue(Protocol.hasNoTimeout("perm.request")); assertFalse(Protocol.isLong("perm.request"))
    }
}
