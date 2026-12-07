package com.audioid.app.ui

import org.junit.Assert.fail
import org.junit.Test
import java.io.File

/** 01 "MUST NOT": the UI layer depends only on `api.CoreApi`; no shell/service/saf, no network, no own persistence. */
class UiLayerArchitectureTest {
    private val forbidden = listOf(
        Regex("^import com\\.audioid\\.app\\.(shell|nativebridge|service|saf|audio|notify|system|core|native)\\b"),
        Regex("^import android\\.content\\.SharedPreferences"),
        Regex("^import androidx\\.datastore"),
        Regex("^import android\\.database"),
        Regex("^import androidx\\.room"),
        Regex("^import java\\.net\\."),
        Regex("^import okhttp3"),
        Regex("^import android\\.net\\."),
        Regex("^import java\\.io\\.File(OutputStream|Writer)?\\b"),
    )

    private fun scan(dir: String): List<String> {
        val out = ArrayList<String>()
        File(dir).walkTopDown().filter { it.extension == "kt" }.forEach { f ->
            f.readLines().forEachIndexed { i, line -> forbidden.forEach { if (it.containsMatchIn(line)) out.add("${f.path}:${i + 1}: $line") } }
        }
        return out
    }

    @Test fun uiAndApiDoNotTouchPlatformLayers() {
        val bad = scan("src/main/kotlin/com/audioid/app/ui") + scan("src/main/kotlin/com/audioid/app/api")
        if (bad.isNotEmpty()) fail("forbidden imports in UI layer:\n" + bad.joinToString("\n"))
    }

    @Test fun releaseSourcesDoNotReferenceTheFake() {
        val bad = ArrayList<String>()
        File("src/main/kotlin").walkTopDown().filter { it.extension == "kt" }.forEach { f ->
            if (f.readText().contains("com.audioid.app.fake")) bad.add(f.path)
        }
        if (bad.isNotEmpty()) fail("main sources must not depend on the debug-only FakeCoreApi: $bad")
    }
}
