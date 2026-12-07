package com.audioid.app

import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File

/**
 * Layering rules (03 §14, D-31). Runs on sources, so it needs no device. Gradle runs unit tests with the module
 * directory as the working directory.
 */
class ArchitectureTest {
    private val srcRoot = File("src/main/kotlin/com/audioid/app")
    private val base = "com.audioid.app"

    private class Import(val file: File, val target: String)

    private fun files(pkg: String) = File(srcRoot, pkg).walkTopDown().filter { it.isFile && it.extension == "kt" }.toList()

    private fun imports(files: List<File>): List<Import> = files.flatMap { f ->
        f.readLines().filter { it.startsWith("import ") }.map { Import(f, it.removePrefix("import ").trim()) }
    }

    private fun assertNone(what: String, violations: List<String>) =
        assertTrue("$what:\n${violations.joinToString("\n")}", violations.isEmpty())

    @Test fun sourcesAreWhereTheTestExpectsThem() {
        assertTrue("run from the :app module directory", srcRoot.isDirectory)
        assertTrue(files("shell").isNotEmpty() && files("ui").isNotEmpty())
    }

    @Test fun uiDependsOnApiOnly() {
        val forbidden = listOf("nativebridge", "service", "saf", "audio", "notify", "system", "shell", "perm", "backup", "diag", "app")
        val bad = imports(files("ui")).filter { i -> forbidden.any { i.target.startsWith("$base.$it.") } }
        assertNone("ui must talk to the shell only through com.audioid.app.api", bad.map { "${it.file.name}: ${it.target}" })
    }

    @Test fun shellDoesNotKnowUiOrCompose() {
        val shellPackages = listOf("api", "nativebridge", "shell", "saf", "audio", "service", "notify", "perm", "system", "backup", "diag")
        val all = shellPackages.flatMap { files(it) }
        val bad = imports(all).filter { it.target.startsWith("$base.ui") || it.target.startsWith("androidx.compose") }
        assertNone("shell must not import ui or compose", bad.map { "${it.file.name}: ${it.target}" })
    }

    @Test fun apiHasNoAndroidDependencies() {
        val bad = imports(files("api")).filter { it.target.startsWith("android.") || it.target.startsWith("androidx.") }
        assertNone("api may use org.json only", bad.map { "${it.file.name}: ${it.target}" })
    }

    @Test fun androidVersionChecksLiveOnlyInApiCaps() {
        val bad = files(".").filter { it.name != "ApiCaps.kt" }
            .filter { f -> f.readLines().any { it.contains("SDK_INT") && !it.trimStart().startsWith("//") && !it.trimStart().startsWith("*") } }
        assertNone("D-31: SDK_INT only in system/ApiCaps.kt", bad.map { it.name })
    }

    @Test fun noGlobalScopeOrRunBlockingOrWebView() {
        val bad = files(".").flatMap { f ->
            f.readLines().filter { l ->
                !l.trimStart().startsWith("//") && !l.trimStart().startsWith("*") &&
                    (l.contains("GlobalScope") || l.contains("runBlocking") || l.contains("WebView") || l.contains("androidx.webkit"))
            }.map { "${f.name}: ${it.trim()}" }
        }
        assertNone("no GlobalScope/runBlocking/WebView", bad)
    }

    @Test fun manifestHasNoInternetAndNoBackup() {
        val manifest = File("src/main/AndroidManifest.xml").readText()
        assertTrue(!manifest.contains("android.permission.INTERNET"))
        assertTrue(manifest.contains("android:allowBackup=\"false\""))
        assertTrue(!File("build.gradle.kts").readText().contains("androidx.webkit"))
    }
}
