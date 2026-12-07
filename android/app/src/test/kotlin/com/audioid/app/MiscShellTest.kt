package com.audioid.app

import com.audioid.app.api.CoreEvent
import com.audioid.app.diag.LogFile
import com.audioid.app.diag.NoopLog
import com.audioid.app.notify.RecognitionNotifier
import com.audioid.app.notify.RecognitionRing
import com.audioid.app.service.CompilePauseFlags
import com.audioid.app.shell.Protocol
import com.audioid.app.system.ExitInfoReader
import com.audioid.app.system.ThermalLevel
import com.audioid.app.system.ThermalMapping
import com.audioid.app.system.WarningCenter
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.ByteArrayOutputStream
import java.nio.file.Files
import java.util.zip.ZipInputStream

class MiscShellTest {
    // ── RecognitionNotifier (D-22) ──────────────────────────────────────────────────────────
    private class Posted(val id: Int, val title: String)

    private fun match(name: String?, notify: Boolean = true) = CoreEvent(
        "listen.match", 7, 1, JSONObject().apply {
            if (name != null) put("name", name)
            put("notify", notify); put("track_id", 1); put("confidence", 0.9)
        },
    )

    @Test fun recognitionTitleIsExactlyTheFileNameAndIdsFormARingOf10() {
        val posted = mutableListOf<Posted>()
        val n = RecognitionNotifier({ id, t -> posted += Posted(id, t) }, { true }, WarningCenter { _, _ -> }, NoopLog)
        for (i in 0 until 12) n.onEvent(match("Track_%02d.mp3".format(i)))
        assertEquals((0 until 12).map { "Track_%02d.mp3".format(it) }, posted.map { it.title })
        assertEquals((0 until 12).map { 1100 + it % 10 }, posted.map { it.id })
    }

    @Test fun recognitionRespectsNotifyFlagAndIgnoresOtherEvents() {
        val posted = mutableListOf<Posted>()
        val n = RecognitionNotifier({ id, t -> posted += Posted(id, t) }, { true }, WarningCenter { _, _ -> }, NoopLog)
        n.onEvent(match("a.mp3", notify = false))
        n.onEvent(match(null))
        n.onEvent(CoreEvent("queue.finished", 1, 1, JSONObject().put("name", "x")))
        assertTrue(posted.isEmpty())
    }

    @Test fun disabledNotificationsRaiseWarningOnceAndShowNothing() {
        val emitted = mutableListOf<JSONObject>()
        val n = RecognitionNotifier({ _, _ -> throw AssertionError("must not post") }, { false }, WarningCenter { _, d -> emitted += d }, NoopLog)
        n.onEvent(match("a.mp3")); n.onEvent(match("b.mp3"))
        assertEquals(1, emitted.size)
        assertEquals(Protocol.W_NOTIF_DENIED, emitted.single().getString("code"))
        assertTrue(emitted.single().getBoolean("active"))
    }

    @Test fun ringWrapsAround() {
        val r = RecognitionRing()
        val ids = List(21) { r.next() }
        assertEquals(1100, ids.first()); assertEquals(1109, ids[9]); assertEquals(1100, ids[10]); assertEquals(1100, ids[20])
    }

    // ── WarningCenter ───────────────────────────────────────────────────────────────────────
    @Test fun warningsEmitOnlyOnChangeUnlessReasserted() {
        val out = mutableListOf<Pair<String, Boolean>>()
        val w = WarningCenter { _, d -> out += d.getString("code") to d.getBoolean("active") }
        w.set("W_X", false)                       // nothing active yet → silent
        w.set("W_X", true); w.set("W_X", true)    // one event
        w.set("W_X", true, reassert = true)       // UI re-sync after a snapshot
        w.set("W_X", false); w.set("W_X", false)
        assertEquals(listOf("W_X" to true, "W_X" to true, "W_X" to false), out)
        assertFalse(w.isActive("W_X"))
    }

    // ── pause flags (03 §8.1) ───────────────────────────────────────────────────────────────
    @Test fun autoResumeNeedsAllFlagsClearAndNoManualPause() {
        val f = CompilePauseFlags()
        assertTrue(f.canAutoResume())
        f.pausedByThermal = true; assertFalse(f.canAutoResume()); f.pausedByThermal = false
        f.pausedByPower = true; assertFalse(f.canAutoResume()); f.pausedByPower = false
        f.userPaused = true; assertFalse(f.canAutoResume())
        f.clearAll(); assertTrue(f.canAutoResume())
    }

    // ── thermal ─────────────────────────────────────────────────────────────────────────────
    @Test fun thermalStatusMapping() {
        assertEquals(ThermalLevel.NONE, ThermalMapping.fromStatus(0))
        assertEquals(ThermalLevel.LIGHT, ThermalMapping.fromStatus(1))
        assertEquals(ThermalLevel.MODERATE, ThermalMapping.fromStatus(2))
        assertEquals(ThermalLevel.SEVERE, ThermalMapping.fromStatus(3))
        for (s in 4..6) assertEquals(ThermalLevel.CRITICAL, ThermalMapping.fromStatus(s))
        assertTrue(ThermalLevel.CRITICAL.isSevere); assertTrue(ThermalLevel.NONE.isCool); assertFalse(ThermalLevel.MODERATE.isCool)
    }

    @Test fun batteryTemperatureHasHysteresisOnAndroid9() {
        var level = ThermalLevel.LIGHT
        fun feed(tenths: Int) { level = ThermalMapping.fromBatteryTemp(tenths, level) }
        feed(360); assertEquals(ThermalLevel.LIGHT, level)
        feed(400); assertEquals(ThermalLevel.MODERATE, level)
        feed(420); assertEquals(ThermalLevel.SEVERE, level)       // ≥ 42.0 °C
        feed(400); assertEquals(ThermalLevel.SEVERE, level)       // still hot: no flapping
        feed(381); assertEquals(ThermalLevel.SEVERE, level)
        feed(380); assertEquals(ThermalLevel.LIGHT, level)        // ≤ 38.0 °C
    }

    // ── exit reasons ────────────────────────────────────────────────────────────────────────
    @Test fun exitReasonNames() {
        assertEquals("CRASH_NATIVE", ExitInfoReader.reasonName(5))
        assertEquals("LOW_MEMORY", ExitInfoReader.reasonName(3))
        assertEquals("REASON_99", ExitInfoReader.reasonName(99))
        assertTrue(3 in ExitInfoReader.SUSPICIOUS); assertFalse(10 in ExitInfoReader.SUSPICIOUS)   // USER_REQUESTED is not a kill
    }

    // ── log file ────────────────────────────────────────────────────────────────────────────
    @Test fun logRotatesToThreeFilesAndDropsDebugInRelease() {
        val dir = Files.createTempDirectory("audioid-log").toFile()
        val log = LogFile(dir, debug = false, maxBytes = 300, files = 3)
        repeat(60) { log.i("t", "line number $it with some padding to grow the file") }
        log.d("t", "debug line must not appear")
        log.flush()
        assertTrue(dir.resolve("app.log").exists()); assertTrue(dir.resolve("app.log.1").exists()); assertTrue(dir.resolve("app.log.2").exists())
        assertFalse(dir.resolve("app.log.3").exists())
        assertTrue(dir.listFiles()!!.none { it.readText().contains("debug line") })
        dir.deleteRecursively()
    }

    @Test fun logZipContainsTheLogFiles() {
        val dir = Files.createTempDirectory("audioid-log").toFile()
        val log = LogFile(dir, debug = true, maxBytes = 200, files = 3)
        repeat(20) { log.e("t", "error number $it padded padded padded padded", IllegalStateException("x")) }
        val bytes = ByteArrayOutputStream()
        val written = log.zipTo(bytes)
        assertEquals(bytes.size().toLong(), written)
        val names = mutableListOf<String>()
        ZipInputStream(bytes.toByteArray().inputStream()).use { z -> generateSequence { z.nextEntry }.forEach { names += it.name } }
        assertTrue(names.contains("app.log")); assertTrue(names.all { it.startsWith("app.log") })
        dir.deleteRecursively()
    }
}
