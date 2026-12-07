package com.audioid.app.debug

import android.content.Intent
import android.content.res.AssetManager
import com.audioid.app.fake.FakeCoreApi
import com.audioid.app.fake.Scenario
import kotlinx.coroutines.CoroutineScope

/**
 * 01 §11 / 03 §11: the shell's MainActivity (debug) can call this to swap the real core for the fake without Rust:
 * `adb shell am start -n <id>/.MainActivity --es mock default --es perm denied --ei latencyMs 800 --el seed 7`.
 * Returns null when the `mock` extra is absent (then the shell builds `CoreApiImpl` as usual).
 */
object FakeFromIntent {
    fun create(intent: Intent, assets: AssetManager, scope: CoroutineScope): FakeCoreApi? {
        val name = intent.getStringExtra("mock") ?: return null
        var sc = runCatching { Scenario.fromJson(assets.open("scenarios/$name.json").bufferedReader().use { it.readText() }) }.getOrDefault(Scenario(name = name))
        intent.getStringExtra("perm")?.let { sc = sc.copy(perm = it) }
        if (intent.hasExtra("latencyMs")) sc = sc.copy(latencyMs = intent.getIntExtra("latencyMs", 0).toLong())
        if (intent.hasExtra("seed")) sc = sc.copy(seed = intent.getLongExtra("seed", 1))
        return FakeCoreApi(scope, sc)
    }
}
