package com.audioid.app.ui

import com.audioid.app.ui.i18n.ErrorCodes
import com.audioid.app.ui.model.TrackStatus
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test
import java.io.File

/** Guards 01 §8: every text is in strings.xml, every referenced key exists, every error code and status has a text. */
class ResourcesTest {
    private val main = File("src/main")
    private val keys: Set<String> by lazy {
        Regex("<string name=\"([a-z0-9_]+)\"").findAll(File(main, "res/values/strings.xml").readText()).map { it.groupValues[1] }.toSet()
    }
    private fun kotlinFiles() = File(main, "kotlin/com/audioid/app/ui").walkTopDown().filter { it.extension == "kt" }.toList()

    @Test fun everyErrorCodeAndWarningHasAText() {
        (ErrorCodes.ERRORS + ErrorCodes.WARNINGS).forEach { assertTrue("no text for $it", ErrorCodes.key(it) in keys) }
        assertTrue("err_internal" in keys)
        ErrorCodes.STATE_REASONS.forEach { assertTrue("err_state_$it" in keys) }
        assertTrue("err_state" in keys)
    }

    @Test fun everyStatusAndPluralFormHasAText() {
        TrackStatus.values().forEach { assertTrue("status_${it.wire}", "status_${it.wire}" in keys) }
        listOf("songs", "songs_acc", "libraries", "libraries_acc", "records_acc", "files").forEach { p ->
            listOf("one", "few", "many").forEach { assertTrue("${p}_$it", "${p}_$it" in keys) }
        }
    }

    @Test fun everyReferencedKeyExistsAndEveryKeyIsUsed() {
        val used = kotlinFiles().flatMap { f -> Regex("R\\.string\\.([a-z0-9_]+)").findAll(f.readText()).map { it.groupValues[1] }.toList() }.toSet()
        val missing = used - keys
        if (missing.isNotEmpty()) fail("keys used in code but missing from strings.xml: $missing")
        // keys built from codes/enums are referenced through ErrorCodes/TrackStatus tests above; none may be orphaned otherwise
        val orphans = keys - used
        if (orphans.isNotEmpty()) fail("keys in strings.xml never referenced: $orphans")
    }

    @Test fun noHardcodedUserTextInUi() {
        val cyr = Regex("\"[^\"\\n]*[А-Яа-яІіЇїЄє][^\"\\n]*\"")
        val offenders = ArrayList<String>()
        for (f in kotlinFiles()) {
            val rel = f.path.replace('\\', '/')
            if (!(rel.contains("/ui/screens/") || rel.contains("/ui/components/") || rel.endsWith("AudioIdRoot.kt"))) continue
            val code = f.readText().replace(Regex("/\\*[\\s\\S]*?\\*/"), "").lines().map { it.replace(Regex("//.*$"), "") }
            code.forEachIndexed { i, line -> if (cyr.containsMatchIn(line)) offenders.add("${f.name}:${i + 1}: ${line.trim()}") }
        }
        if (offenders.isNotEmpty()) fail("hardcoded Ukrainian text (move to strings.xml):\n" + offenders.joinToString("\n"))
    }
}
