package com.audioid.app.ui.screens.settings

import android.media.AudioManager
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.defaultMinSize
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Slider
import androidx.compose.material3.SliderDefaults
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.MutableState
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.sp
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.audioid.app.R
import com.audioid.app.ui.components.AudioCard
import com.audioid.app.ui.components.AudioSwitch
import com.audioid.app.ui.components.Bar
import com.audioid.app.ui.components.ConfirmDialog
import com.audioid.app.ui.components.Header
import com.audioid.app.ui.components.HeaderTitle
import com.audioid.app.ui.components.Mut
import com.audioid.app.ui.components.SectionTitle
import com.audioid.app.ui.components.Segmented
import com.audioid.app.ui.components.Txt
import com.audioid.app.ui.format.Formatters
import com.audioid.app.ui.model.ListenRun
import com.audioid.app.ui.model.QueueRun
import com.audioid.app.ui.model.SettingKeys
import com.audioid.app.ui.model.SettingsState
import com.audioid.app.ui.screens.PackExportSheet
import com.audioid.app.ui.screens.PackImportSheet
import com.audioid.app.ui.store.AppStore
import com.audioid.app.ui.theme.ThemeMode
import com.audioid.app.ui.theme.Ui
import kotlin.math.roundToInt

private val SENS = listOf("strict", "balanced", "sensitive", "custom")

/** `listen.repeat_min_gap_s` moves in 5 s steps (core range 5..120). */
private const val REPEAT_GAP_STEP_S = 5

/**
 * Numeric settings with an "off" or "auto" state are a switch plus a slider that exists only while the value applies; the slider
 * covers real values only. These are the UI ranges (clamped to the core's `settings.get.ranges`) and the values a switch starts from.
 */
private const val PAUSE_DEFAULT_S = 5
private const val PAUSE_STEP_S = 5
private const val PAUSE_SLIDER_MAX_S = 120
private const val AUTO_STOP_STEP_MIN = 10
private const val AUTO_STOP_SLIDER_MAX_MIN = 240
private const val AUTO_STOP_DEFAULT_MIN = 60
private const val HISTORY_STEP = 1000
private const val HISTORY_SLIDER_MAX = 20000
private const val MEMORY_MANUAL_DEFAULT_MB = 512
private const val CUSTOM_SPAN_STEP_MS = 100

/** Core floor and step for `memory.limit_mb` (memory.rs): the slider moves only on these values. */
private const val MEMORY_FLOOR_MB = 256
private const val MEMORY_STEP_MB = 64
private const val MEMORY_DEFAULT_CEILING_MB = 1024

/** Third bottom-bar slot. Every value comes from `settings.get` (ranges too); changes go through `settings.set` (debounced in the VM). */
@Composable
fun SettingsScreen(store: AppStore, vm: SettingsViewModel) {
    val s by vm.settings.collectAsStateWithLifecycle()
    val ui by vm.ui.collectAsStateWithLifecycle()
    val app by store.state.collectAsStateWithLifecycle()
    val idle = app.queue.state == QueueRun.Idle && app.listen.state == ListenRun.Idle
    var confirmRestore by rememberSaveable { mutableStateOf(false) }

    Column(Modifier.fillMaxSize()) {
        Header { HeaderTitle(stringResource(R.string.settings_title), Modifier.weight(1f)) }
        Column(Modifier.weight(1f).verticalScroll(rememberScrollState()).padding(horizontal = 20.dp).padding(bottom = 20.dp)) {

            Group(R.string.settings_group_listen) {
                val w = s.range(SettingKeys.WINDOW_S, 8, 60)
                // The window stored before the slider was touched; see SettingsState.windowToStore.
                val storedWindow = remember(s.bool(SettingKeys.ROBUST)) { s.int(SettingKeys.WINDOW_S, 10) }
                SliderRow(stringResource(R.string.setting_window), s.windowS(), s.windowMinS(), w.max, stringResource(R.string.unit_s)) {
                    vm.set(SettingKeys.WINDOW_S, s.windowToStore(it, storedWindow))
                }
                val pr = s.range(SettingKeys.PAUSE_S, 0, 600)
                val pause = s.int(SettingKeys.PAUSE_S, 5)
                val lastPause = rememberLastValue(pause, pause > 0, PAUSE_DEFAULT_S)
                SwitchRow(stringResource(R.string.setting_pause), pause > 0) { vm.set(SettingKeys.PAUSE_S, if (it) lastPause.value else 0) }
                if (pause > 0) SliderRow(
                    stringResource(R.string.setting_pause_length), pause, maxOf(pr.min, PAUSE_STEP_S), minOf(pr.max, PAUSE_SLIDER_MAX_S),
                    stringResource(R.string.unit_s), step = PAUSE_STEP_S,
                ) { vm.set(SettingKeys.PAUSE_S, it) }
                SegRow(
                    stringResource(R.string.setting_sensitivity),
                    listOf(stringResource(R.string.sens_strict), stringResource(R.string.sens_balanced), stringResource(R.string.sens_sensitive), stringResource(R.string.sens_custom)),
                    SENS.indexOf(s.str(SettingKeys.SENSITIVITY, "balanced")).coerceAtLeast(0),
                    hint = stringResource(listOf(R.string.sens_hint_strict, R.string.sens_hint_balanced, R.string.sens_hint_sensitive, R.string.sens_hint_custom)[SENS.indexOf(s.str(SettingKeys.SENSITIVITY, "balanced")).coerceAtLeast(0)]),
                ) { vm.set(SettingKeys.SENSITIVITY, SENS[it]) }
                if (s.str(SettingKeys.SENSITIVITY, "balanced") == "custom") CustomTuning(s, vm)
                val robust = s.bool(SettingKeys.ROBUST)
                SwitchRow(stringResource(R.string.setting_robust), robust) { vm.set(SettingKeys.ROBUST, it) }
                Mut(stringResource(R.string.setting_robust_hint), Modifier.padding(bottom = 8.dp))
                MicTestRow(s, vm)
                SwitchRow(stringResource(R.string.setting_repeat_guard), s.bool(SettingKeys.REPEAT_GUARD, true)) { vm.set(SettingKeys.REPEAT_GUARD, it) }
                if (s.bool(SettingKeys.REPEAT_GUARD, true)) {
                    val gap = s.range(SettingKeys.REPEAT_MIN_GAP_S, 5, 120)
                    SliderRow(
                        stringResource(R.string.setting_repeat_gap), s.int(SettingKeys.REPEAT_MIN_GAP_S, 15), gap.min, gap.max,
                        stringResource(R.string.unit_s), step = REPEAT_GAP_STEP_S,
                    ) { vm.set(SettingKeys.REPEAT_MIN_GAP_S, it) }
                }
                val stopRange = s.range(SettingKeys.AUTO_STOP_MIN, 0, 1440)
                val stop = s.int(SettingKeys.AUTO_STOP_MIN, 0)
                val lastStop = rememberLastValue(stop, stop > 0, AUTO_STOP_DEFAULT_MIN)
                SwitchRow(stringResource(R.string.setting_auto_stop), stop > 0) { vm.set(SettingKeys.AUTO_STOP_MIN, if (it) lastStop.value else 0) }
                if (stop > 0) SliderRow(
                    stringResource(R.string.setting_auto_stop_after), stop, maxOf(stopRange.min, AUTO_STOP_STEP_MIN), minOf(stopRange.max, AUTO_STOP_SLIDER_MAX_MIN),
                    stringResource(R.string.unit_min), step = AUTO_STOP_STEP_MIN,
                ) { vm.set(SettingKeys.AUTO_STOP_MIN, it) }
                // A robust session never skips quiet audio, so the switch would do nothing.
                if (!robust) SwitchRow(stringResource(R.string.setting_energy_gate), s.bool(SettingKeys.ENERGY_GATE, true)) { vm.set(SettingKeys.ENERGY_GATE, it) }
                val th = s.range(SettingKeys.LISTEN_THREADS, 1, 4)
                if (th.max > th.min) {
                    SliderRow(stringResource(R.string.setting_listen_threads), s.int(SettingKeys.LISTEN_THREADS, 1), th.min, th.max, "") { vm.set(SettingKeys.LISTEN_THREADS, it) }
                    if (s.int(SettingKeys.LISTEN_THREADS, 1) > 1) Mut(stringResource(R.string.setting_listen_threads_hint), Modifier.padding(bottom = 8.dp))
                }
                IndexRamRow(s, vm)
            }

            Group(R.string.settings_group_compile) {
                val r = s.range(SettingKeys.CONCURRENCY, 1, 4)
                if (r.max > r.min) SliderRow(stringResource(R.string.setting_concurrency), s.int(SettingKeys.CONCURRENCY, 1), r.min, r.max, "") { vm.set(SettingKeys.CONCURRENCY, it) }
                if (s.int(SettingKeys.CONCURRENCY, 1) > 1) Mut(stringResource(R.string.setting_concurrency_hint), Modifier.padding(bottom = 8.dp))
                val mem = s.range(SettingKeys.MEMORY_LIMIT, 0, MEMORY_DEFAULT_CEILING_MB)
                // highest value on the 64 MB grid the device allows; below two grid values there is nothing to choose
                val memTop = if (mem.max < MEMORY_FLOOR_MB) 0 else MEMORY_FLOOR_MB + (mem.max - MEMORY_FLOOR_MB) / MEMORY_STEP_MB * MEMORY_STEP_MB
                if (memTop > MEMORY_FLOOR_MB) {
                    val limit = s.int(SettingKeys.MEMORY_LIMIT, 0)
                    val lastMem = rememberLastValue(limit, limit > 0, minOf(MEMORY_MANUAL_DEFAULT_MB, memTop))
                    SwitchRow(stringResource(R.string.setting_memory), limit == 0) { vm.set(SettingKeys.MEMORY_LIMIT, if (it) 0 else lastMem.value) }
                    if (limit == 0) {
                        Mut(stringResource(R.string.setting_memory_hint_auto), Modifier.padding(bottom = 8.dp))
                    } else {
                        SliderRow(
                            stringResource(R.string.setting_memory_limit), limit, MEMORY_FLOOR_MB, memTop,
                            stringResource(R.string.unit_mb), step = MEMORY_STEP_MB,
                        ) { vm.set(SettingKeys.MEMORY_LIMIT, it) }
                        Mut(stringResource(R.string.setting_memory_hint), Modifier.padding(bottom = 8.dp))
                    }
                }
                SwitchRow(stringResource(R.string.setting_only_charging), s.bool(SettingKeys.ONLY_CHARGING)) { vm.set(SettingKeys.ONLY_CHARGING, it) }
                SwitchRow(stringResource(R.string.setting_auto_dups), s.bool(SettingKeys.AUTO_DUP_SCAN, true)) { vm.set(SettingKeys.AUTO_DUP_SCAN, it) }
                ButtonRow(stringResource(R.string.setting_find_dups), enabled = !ui.isBusy("dups"), onClick = vm::scanDuplicates)
            }

            Group(R.string.settings_group_notifications) {
                SwitchRow(stringResource(R.string.setting_notify_recognition), s.bool(SettingKeys.NOTIFY_RECOGNITION, true)) { vm.set(SettingKeys.NOTIFY_RECOGNITION, it) }
                SwitchRow(stringResource(R.string.setting_notify_done), s.bool(SettingKeys.NOTIFY_COMPILE_DONE)) { vm.set(SettingKeys.NOTIFY_COMPILE_DONE, it) }
                ButtonRow(stringResource(R.string.setting_system_notifications)) { vm.openSystemSettings("notifications") }
            }

            Group(R.string.settings_group_appearance) {
                val mode = ThemeMode.from(s.str(SettingKeys.THEME, "system"))
                Segmented(
                    listOf(stringResource(R.string.theme_system), stringResource(R.string.theme_dark), stringResource(R.string.theme_light)),
                    ThemeMode.values().indexOf(mode), { vm.set(SettingKeys.THEME, ThemeMode.values()[it].wire) }, Modifier.padding(vertical = 8.dp),
                )
            }

            Group(R.string.settings_group_exchange) {
                Mut(stringResource(R.string.exchange_note), Modifier.padding(top = 8.dp, bottom = 4.dp))
                if (ui.isBusy("pack_import") || ui.isBusy("pack_export")) {
                    val p = ui.packProgress
                    Column(Modifier.padding(vertical = 8.dp)) {
                        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
                            Mut(stringResource(if (p?.phase == "import") R.string.pack_phase_import else R.string.pack_phase_export))
                            if (p != null) Mut(stringResource(R.string.progress_of, p.done, p.total))
                        }
                        Box(Modifier.padding(top = 6.dp)) { Bar({ p?.let { it.done.toFloat() / it.total.coerceAtLeast(1) } ?: 0f }) }
                    }
                }
                ButtonRow(stringResource(R.string.action_import_pack), enabled = !ui.isBusy("pack_import"), onClick = vm::importPack)
                ButtonRow(stringResource(R.string.action_export_all), enabled = !ui.isBusy("pack_export"), onClick = vm::exportAllCompiled)
            }

            Group(R.string.settings_group_data) {
                val hist = s.range(SettingKeys.HISTORY_MAX_ROWS, 100, 100_000)
                SliderRow(
                    stringResource(R.string.setting_history_max), s.int(SettingKeys.HISTORY_MAX_ROWS, 5000),
                    maxOf(hist.min, HISTORY_STEP), minOf(hist.max, HISTORY_SLIDER_MAX), "", step = HISTORY_STEP,
                    display = { Formatters.number(it) },
                ) { vm.set(SettingKeys.HISTORY_MAX_ROWS, it) }
                ButtonRow(stringResource(R.string.action_backup), enabled = !ui.isBusy("backup_export"), onClick = vm::createBackup)
                ButtonRow(stringResource(R.string.action_restore), enabled = idle && !ui.isBusy("backup_import")) { confirmRestore = true }
                if (!idle) Mut(stringResource(R.string.restore_needs_idle), Modifier.padding(bottom = 8.dp))
            }

            Group(R.string.settings_group_diagnostics) {
                ButtonRow(stringResource(R.string.action_export_logs), enabled = !ui.isBusy("logs"), onClick = vm::exportLogs)
                ButtonRow(stringResource(R.string.action_rebuild_index), enabled = !ui.isBusy("rebuild"), onClick = vm::rebuildIndex)
                Mut(stringResource(R.string.rebuild_hint), Modifier.padding(bottom = 8.dp))
                ButtonRow(stringResource(R.string.action_battery_settings)) { vm.openSystemSettings("battery") }
                val d = ui.diag
                Mut(
                    stringResource(R.string.diag_battery, stringResource(if (app.perms.batteryUnrestricted) R.string.diag_battery_free else R.string.diag_battery_limited)) + "\n" +
                        stringResource(R.string.diag_versions, app.appVersion, app.algoVersion, d?.abi ?: "—", d?.let { Formatters.size(it.freeStorageBytes) } ?: Formatters.size(app.system.storageFreeBytes)),
                    Modifier.padding(top = 4.dp, bottom = 12.dp),
                )
            }
        }
    }

    if (confirmRestore) ConfirmDialog(
        stringResource(R.string.restore_title), stringResource(R.string.restore_text), stringResource(R.string.action_restore_confirm),
        onConfirm = vm::restoreBackup, onDismiss = { confirmRestore = false },
    )
    ui.packImport?.let { PackImportSheet(it, created = true, onDismiss = vm::dismissPackImport) }
    ui.packExport?.let { PackExportSheet(it, vm::dismissPackExport) }
}

@Composable
private fun Group(titleRes: Int, content: @Composable ColumnScope.() -> Unit) {
    SectionTitle(stringResource(titleRes))
    AudioCard { Column(content = content) }
}

@Composable
private fun SliderRow(
    label: String, value: Int, min: Int, max: Int, suffix: String, step: Int = 1,
    display: (Int) -> String = { if (suffix.isBlank()) "$it" else "$it ${suffix.trim()}" },
    onChange: (Int) -> Unit,
) {
    val c = Ui.c
    Column(Modifier.fillMaxWidth()) {
        Row(Modifier.fillMaxWidth().defaultMinSize(minHeight = 52.dp), horizontalArrangement = Arrangement.SpaceBetween, verticalAlignment = Alignment.CenterVertically) {
            Txt(label, Modifier.weight(1f))
            Txt(display(value), weight = FontWeight.Bold)
        }
        // Continuous track (no tick marks); the value is snapped to the step in the callback.
        Slider(
            value = value.toFloat().coerceIn(min.toFloat(), max.toFloat()),
            onValueChange = { raw ->
                val snapped = min + ((raw - min) / step).roundToInt() * step
                onChange(snapped.coerceIn(min, max))
            },
            valueRange = min.toFloat()..max.toFloat(),
            colors = SliderDefaults.colors(thumbColor = c.ac, activeTrackColor = c.ac, inactiveTrackColor = c.sf2),
        )
    }
}

/** Last real value of a switchable setting (this session): switching it back on restores it instead of a fixed default. */
@Composable
private fun rememberLastValue(current: Int, isReal: Boolean, default: Int): MutableState<Int> {
    val last = rememberSaveable { mutableStateOf(default) }
    LaunchedEffect(current, isReal) { if (isReal) last.value = current }
    return last
}

@Composable
private fun SwitchRow(label: String, checked: Boolean, onChange: (Boolean) -> Unit) {
    Row(Modifier.fillMaxWidth().defaultMinSize(minHeight = 52.dp), horizontalArrangement = Arrangement.spacedBy(12.dp), verticalAlignment = Alignment.CenterVertically) {
        Txt(label, Modifier.weight(1f))
        AudioSwitch(checked, label, onChange)
    }
}

/** Temporary, test/mic-compare only: lets one build compare the two microphone sources on a phone. */
@Composable
private fun MicTestRow(s: SettingsState, vm: SettingsViewModel) {
    val audio = LocalContext.current.getSystemService(AudioManager::class.java)
    val rawSupported = audio?.getProperty(AudioManager.PROPERTY_SUPPORT_AUDIO_SOURCE_UNPROCESSED) == "true"
    SwitchRow(stringResource(R.string.setting_mic_voice), s.bool(SettingKeys.MIC_VOICE)) { vm.set(SettingKeys.MIC_VOICE, it) }
    Mut(stringResource(if (rawSupported) R.string.setting_mic_voice_hint else R.string.setting_mic_voice_same), Modifier.padding(bottom = 8.dp))
}

/** Sliders of the `custom` sensitivity: every threshold the presets set, within the core's ranges. */
@Composable
private fun CustomTuning(s: SettingsState, vm: SettingsViewModel) {
    val ev = s.range(SettingKeys.CUSTOM_EVAL_MS, 23, 2000)
    SliderRow(stringResource(R.string.custom_eval), s.int(SettingKeys.CUSTOM_EVAL_MS, 500), ev.min, ev.max, stringResource(R.string.unit_ms)) { vm.set(SettingKeys.CUSTOM_EVAL_MS, it) }
    val votes = s.range(SettingKeys.CUSTOM_MIN_VOTES, 4, 80)
    SliderRow(stringResource(R.string.custom_votes), s.int(SettingKeys.CUSTOM_MIN_VOTES, 14), votes.min, votes.max, "") { vm.set(SettingKeys.CUSTOM_MIN_VOTES, it) }
    val ratio = s.range(SettingKeys.CUSTOM_RATIO_X10, 10, 60)
    SliderRow(
        stringResource(R.string.custom_ratio), s.int(SettingKeys.CUSTOM_RATIO_X10, 25), ratio.min, ratio.max, "",
        display = { "${it / 10},${it % 10}×" },
    ) { vm.set(SettingKeys.CUSTOM_RATIO_X10, it) }
    val span = s.range(SettingKeys.CUSTOM_MIN_SPAN_MS, 500, 8000)
    SliderRow(
        stringResource(R.string.custom_span), s.int(SettingKeys.CUSTOM_MIN_SPAN_MS, 3000), span.min, span.max,
        stringResource(R.string.unit_ms), step = CUSTOM_SPAN_STEP_MS,
    ) { vm.set(SettingKeys.CUSTOM_MIN_SPAN_MS, it) }
    val buckets = s.range(SettingKeys.CUSTOM_MIN_BUCKETS, 1, 8)
    SliderRow(stringResource(R.string.custom_buckets), s.int(SettingKeys.CUSTOM_MIN_BUCKETS, 3), buckets.min, buckets.max, "") { vm.set(SettingKeys.CUSTOM_MIN_BUCKETS, it) }
    val confirmations = s.range(SettingKeys.CUSTOM_CONFIRMATIONS, 1, 5)
    SliderRow(stringResource(R.string.custom_confirmations), s.int(SettingKeys.CUSTOM_CONFIRMATIONS, 2), confirmations.min, confirmations.max, "") { vm.set(SettingKeys.CUSTOM_CONFIRMATIONS, it) }
    Mut(stringResource(R.string.custom_hint), Modifier.padding(bottom = 8.dp))
}

/** Switch plus slider for `listen.index_ram_mb` (same floor, step and device ceiling as the compile memory limit). */
@Composable
private fun IndexRamRow(s: SettingsState, vm: SettingsViewModel) {
    val r = s.range(SettingKeys.INDEX_RAM, 0, MEMORY_DEFAULT_CEILING_MB)
    val top = if (r.max < MEMORY_FLOOR_MB) 0 else MEMORY_FLOOR_MB + (r.max - MEMORY_FLOOR_MB) / MEMORY_STEP_MB * MEMORY_STEP_MB
    if (top <= MEMORY_FLOOR_MB) return
    val limit = s.int(SettingKeys.INDEX_RAM, 0)
    val last = rememberLastValue(limit, limit > 0, minOf(MEMORY_MANUAL_DEFAULT_MB, top))
    SwitchRow(stringResource(R.string.setting_index_ram), limit == 0) { vm.set(SettingKeys.INDEX_RAM, if (it) 0 else last.value) }
    if (limit == 0) {
        Mut(stringResource(R.string.setting_index_ram_hint_auto), Modifier.padding(bottom = 8.dp))
    } else {
        SliderRow(
            stringResource(R.string.setting_index_ram_limit), limit, MEMORY_FLOOR_MB, top,
            stringResource(R.string.unit_mb), step = MEMORY_STEP_MB,
        ) { vm.set(SettingKeys.INDEX_RAM, it) }
        Mut(stringResource(R.string.setting_index_ram_hint), Modifier.padding(bottom = 8.dp))
    }
}

@Composable
private fun SegRow(label: String, options: List<String>, selected: Int, hint: String? = null, onChange: (Int) -> Unit) {
    Column(Modifier.fillMaxWidth().padding(vertical = 6.dp)) {
        Mut(label)
        Segmented(options, selected, onChange, Modifier.padding(top = 8.dp, bottom = 4.dp))
        if (hint != null) Mut(hint, Modifier.padding(bottom = 6.dp))
    }
}

@Composable
private fun ButtonRow(text: String, enabled: Boolean = true, onClick: () -> Unit) {
    Row(
        Modifier.fillMaxWidth().defaultMinSize(minHeight = 54.dp).clickable(enabled = enabled, role = Role.Button, onClick = onClick),
        verticalAlignment = Alignment.CenterVertically,
    ) { Txt(text, size = 16.sp, color = if (enabled) Ui.c.tx else Ui.c.t2) }
}
