package com.audioid.app

import com.audioid.app.backup.FileNames
import com.audioid.app.saf.Child
import com.audioid.app.saf.ChildSource
import com.audioid.app.saf.DocumentScanner
import com.audioid.app.saf.ImportRules
import com.audioid.app.saf.Mp3Filter
import com.audioid.app.saf.ProgressThrottle
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class ImportRulesTest {
    @Test fun mp3FilterAcceptsExtensionOrMime() {
        assertTrue(Mp3Filter.accept("a.mp3", null))
        assertTrue(Mp3Filter.accept("A.MP3", "application/octet-stream"))
        assertTrue(Mp3Filter.accept("noext", "audio/mpeg"))
        assertTrue(Mp3Filter.accept("noext", "AUDIO/MP3"))
        assertFalse(Mp3Filter.accept("a.flac", "audio/flac"))
        assertFalse(Mp3Filter.accept("a.mp3.txt", "text/plain"))
        assertFalse(Mp3Filter.accept(null, null))
    }

    @Test fun batchesOf100() {
        assertEquals(listOf(100, 100, 50), ImportRules.batches((1..250).toList()).map { it.size })
        assertEquals(listOf(100), ImportRules.batches((1..100).toList()).map { it.size })
        assertTrue(ImportRules.batches(emptyList<Int>()).isEmpty())
    }

    @Test fun progressIsThrottledToFourPerSecondButForcedAtPhaseEnds() {
        var now = 0L
        val seen = mutableListOf<Int>()
        val t = ProgressThrottle({ _, done, _ -> seen += done }, { now })
        t.emit("adding", 1, 10); now += 100; t.emit("adding", 2, 10); now += 100; t.emit("adding", 3, 10)
        now += 100; t.emit("adding", 4, 10)                 // 300 ms after the first
        t.emit("adding", 10, 10, force = true)
        assertEquals(listOf(1, 4, 10), seen)
    }

    // ── file names ──────────────────────────────────────────────────────────────────────────
    @Test fun sanitizeRemovesForbiddenCharactersAndControls() {
        assertEquals("Rock90s", FileNames.sanitize("  Rock/90s:*?\"<>|\u0007  "))
        assertEquals("ab", FileNames.sanitize("a\\b"))
    }

    @Test fun sanitizeFallsBackWhenEmpty() {
        assertEquals("audioid-library", FileNames.sanitize(null))
        assertEquals("audioid-library", FileNames.sanitize("   "))
        assertEquals("audioid-library", FileNames.sanitize("/\\:*?\"<>|"))
    }

    @Test fun sanitizeCapsLengthWithoutSplittingSurrogatePairs() {
        assertEquals(60, FileNames.sanitize("x".repeat(100)).length)
        val s = FileNames.sanitize("a".repeat(59) + "😀" + "tail")
        assertEquals("a".repeat(59), s)
        assertTrue(s.none { it.isSurrogate() })
    }

    @Test fun sanitizeKeepsUkrainianNames() {
        assertEquals("Моя бібліотека", FileNames.sanitize("Моя бібліотека"))
    }

    @Test fun datedNames() {
        val now = 1_764_900_000_000L
        assertTrue(FileNames.backupName(now).matches(Regex("audioid-\\d{8}\\.aidb")))
        assertTrue(FileNames.packName("Rock/90s", now).matches(Regex("Rock90s-\\d{8}\\.aipack")))
        assertTrue(FileNames.packName(null, now).matches(Regex("audioid-library-\\d{8}\\.aipack")))
        assertTrue(FileNames.logsName(now).matches(Regex("audioid-logs-\\d{8}\\.zip")))
    }

    @Test fun fallbackNameIsDisplayNameWithoutExtension() {
        assertEquals("Rock 90s", FileNames.stripExtension("Rock 90s.aipack"))
        assertEquals("archive.tar", FileNames.stripExtension("archive.tar.gz"))
        assertEquals("noext", FileNames.stripExtension("noext"))
        assertEquals(".hidden", FileNames.stripExtension(".hidden"))
        assertNull(FileNames.stripExtension("  "))
        assertNull(FileNames.stripExtension(null))
    }

    // ── tree scanning ───────────────────────────────────────────────────────────────────────
    private val dir = "vnd.android.document/directory"

    private class Tree(val nodes: Map<String, List<Child>>) : ChildSource {
        override fun children(parentDocId: String) = nodes[parentDocId].orEmpty()
    }

    private fun file(name: String) = Child("id:$name", name, "audio/mpeg", 1, 1)
    private fun folder(name: String) = Child(name, name, "vnd.android.document/directory", 0, 0)

    @Test fun scannerFindsOnlyMp3InNestedFolders() {
        val tree = Tree(mapOf(
            "root" to listOf(folder("a"), file("1.mp3"), Child("id:note", "note.txt", "text/plain", 1, 1)),
            "a" to listOf(folder("b"), file("2.MP3"), Child("id:x", "x.flac", "audio/flac", 1, 1)),
            "b" to listOf(file("3.mp3")),
        ))
        val r = DocumentScanner(tree).scan("root")
        assertEquals(setOf("1.mp3", "2.MP3", "3.mp3"), r.entries.map { it.name }.toSet())
        assertFalse(r.truncated)
    }

    @Test fun scannerStopsAtDepth8() {
        val nodes = HashMap<String, List<Child>>()
        nodes["root"] = listOf(folder("d1"), file("root.mp3"))
        for (i in 1..10) nodes["d$i"] = listOf(folder("d${i + 1}"), file("f$i.mp3"))
        val r = DocumentScanner(Tree(nodes), maxDepth = 8).scan("root")
        assertEquals(1 + 8, r.entries.size)                 // root + d1..d8
        assertTrue(r.entries.none { it.name == "f9.mp3" })
        assertTrue(r.truncated)
    }

    @Test fun scannerCapsFileCount() {
        val tree = Tree(mapOf("root" to (1..10).map { file("$it.mp3") }))
        val r = DocumentScanner(tree, maxFiles = 3).scan("root")
        assertEquals(3, r.entries.size); assertTrue(r.truncated)
    }

    @Test fun scannerIsCancellable() {
        val tree = Tree(mapOf("root" to listOf(file("1.mp3"))))
        assertTrue(DocumentScanner(tree).scan("root", isCancelled = { true }).entries.isEmpty())
    }

    @Test fun directoryMimeConstantMatchesAndroid() {
        assertTrue(folder("x").isDir); assertFalse(file("x.mp3").isDir)
        assertEquals(dir, "vnd.android.document/directory")
    }
}
