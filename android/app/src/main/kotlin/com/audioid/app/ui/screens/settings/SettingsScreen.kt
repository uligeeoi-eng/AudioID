package com.audioid.app.ui.screens.settings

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
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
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
import com.audioid.app.ui.components.TextBtn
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
import kotlin.math.abs
import kotlin.math.roundToInt

private val AUTO_STOP = listOf(0, 30, 60, 120)
private val HISTORY_MAX = listOf(1000, 5000, 20000)
private val PAUSES = listOf(0, 5, 10, 30, 60)
private val SENS = listOf("strict", "balanced", "sensitive")

/** `listen.repeat_min_gap_s` moves in 5 s steps (core range 5..120). */
private const val REPEAT_GAP_STEP_S = 5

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
                SliderRow(stringResource(R.string.setting_window), s.int(SettingKeys.WINDOW_S, 10), w.min, w.max, stringResource(R.string.unit_s)) { vm.set(SettingKeys.WINDOW_S, it) }
                val pr = s.range(SettingKeys.PAUSE_S, 0, 600)
                PauseRow(s.int(SettingKeys.PAUSE_S, 5), pr.min, pr.max) { vm.set(SettingKeys.PAUSE_S, it) }
                SegRow(
                    stringResource(R.string.setting_sensitivity),
                    listOf(stringResource(R.string.sens_strict), stringResource(R.string.sens_balanced), stringResource(R.string.sens_sensitive)),
                    SENS.indexOf(s.str(SettingKeys.SENSITIVITY, "balanced")).coerceAtLeast(0),
                    hint = stringResource(listOf(R.string.sens_hint_strict, R.string.sens_hint_balanced, R.string.sens_hint_sensitive)[SENS.indexOf(s.str(SettingKeys.SENSITIVITY, "balanced")).coerceAtLeast(0)]),
                ) { vm.set(SettingKeys.SENSITIVITY, SENS[it]) }
                SwitchRow(stringResource(R.string.setting_repeat_guard), s.bool(SettingKeys.REPEAT_GUARD, true)) { vm.set(SettingKeys.REPEAT_GUARD, it) }
                if (s.bool(SettingKeys.REPEAT_GUARD, true)) {
                    val gap = s.range(SettingKeys.REPEAT_MIN_GAP_S, 5, 120)
                    SliderRow(
                        stringResource(R.string.setting_repeat_gap), s.int(SettingKeys.REPEAT_MIN_GAP_S, 15), gap.min, gap.max,
                        stringResource(R.string.unit_s), step = REPEAT_GAP_STEP_S,
                    ) { vm.set(SettingKeys.REPEAT_MIN_GAP_S, it) }
                }
                SegRow(
                    stringResource(R.string.setting_auto_stop),
                    listOf(stringResource(R.string.auto_stop_off), stringResource(R.string.auto_stop_30), stringResource(R.string.auto_stop_60), stringResource(R.string.auto_stop_120)),
                    AUTO_STOP.indexOf(s.int(SettingKeys.AUTO_STOP_MIN, 0)).takeIf { it >= 0 } ?: -1,
                ) { vm.set(SettingKeys.AUTO_STOP_MIN, AUTO_STOP[it]) }
                SwitchRow(stringResource(R.string.setting_energy_gate), s.bool(SettingKeys.ENERGY_GATE, true)) { vm.set(SettingKeys.ENERGY_GATE, it) }
            }

            Group(R.string.settings_group_compile) {
                val r = s.range(SettingKeys.CONCURRENCY, 1, 4)
                if (r.max > r.min) SliderRow(stringResource(R.string.setting_concurrency), s.int(SettingKeys.CONCURRENCY, 1), r.min, r.max, "") { vm.set(SettingKeys.CONCURRENCY, it) }
                if (s.int(SettingKeys.CONCURRENCY, 1) > 1) Mut(stringResource(R.string.setting_concurrency_hint), Modifier.padding(bottom = 8.dp))
                val mem = s.range(SettingKeys.MEMORY_LIMIT, 0, MEMORY_DEFAULT_CEILING_MB)
                MemoryRow(s.int(SettingKeys.MEMORY_LIMIT, 0), mem.max) { vm.set(SettingKeys.MEMORY_LIMIT, it) }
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
                SegRow(
                    stringResource(R.string.setting_history_max), HISTORY_MAX.map { Formatters.number(it) },
                    HISTORY_MAX.indexOf(s.int(SettingKeys.HISTORY_MAX_ROWS, 5000)).takeIf { it >= 0 } ?: -1,
                ) { vm.set(SettingKeys.HISTORY_MAX_ROWS, HISTORY_MAX[it]) }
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
private fun SliderRow(label: String, value: Int, min: Int, max: Int, suffix: String, step: Int = 1, onChange: (Int) -> Unit) {
    val c = Ui.c
    Column(Modifier.fillMaxWidth()) {
        Row(Modifier.fillMaxWidth().defaultMinSize(minHeight = 52.dp), horizontalArrangement = Arrangement.SpaceBetween, verticalAlignment = Alignment.CenterVertically) {
            Txt(label, Modifier.weight(1f))
            Txt("$value$suffix", weight = FontWeight.Bold)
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

/** Slider positions for the memory limit: 0 = automatic, then 256 MB up to the device ceiling in 64 MB steps. */
private fun memoryPositions(ceilingMb: Int): List<Int> =
    listOf(0) + generateSequence(MEMORY_FLOOR_MB) { it + MEMORY_STEP_MB }.takeWhile { it <= ceilingMb }.toList()

/** Memory limit for compilation (`memory.limit_mb`). The ceiling comes from `settings.get.ranges`, so it follows the device. */
@Composable
private fun MemoryRow(value: Int, ceilingMb: Int, onChange: (Int) -> Unit) {
    val c = Ui.c
    val positions = remember(ceilingMb) { memoryPositions(ceilingMb) }
    val index = positions.indices.minBy { abs(positions[it] - value) }
    Column(Modifier.fillMaxWidth()) {
        Row(Modifier.fillMaxWidth().defaultMinSize(minHeight = 52.dp), horizontalArrangement = Arrangement.SpaceBetween, verticalAlignment = Alignment.CenterVertically) {
            Txt(stringResource(R.string.setting_memory), Modifier.weight(1f))
            val current = positions[index]
            Txt(
                if (current == 0) stringResource(R.string.setting_memory_auto) else stringResource(R.string.memory_mb_value, current),
                weight = FontWeight.Bold,
            )
        }
        if (positions.size > 1) Slider(
            value = index.toFloat(), onValueChange = { onChange(positions[it.roundToInt()]) },
            valueRange = 0f..(positions.size - 1).toFloat(), steps = positions.size - 2,
            colors = SliderDefaults.colors(thumbColor = c.ac, activeTrackColor = c.ac, inactiveTrackColor = c.sf2),
        )
        Mut(stringResource(R.string.setting_memory_hint), Modifier.padding(bottom = 8.dp))
    }
}

@Composable
private fun PauseRow(value: Int, min: Int, max: Int, onChange: (Int) -> Unit) {
    Column(Modifier.fillMaxWidth().padding(vertical = 6.dp)) {
        Row(Modifier.fillMaxWidth().defaultMinSize(minHeight = 52.dp), horizontalArrangement = Arrangement.SpaceBetween, verticalAlignment = Alignment.CenterVertically) {
            Txt(stringResource(R.string.setting_pause), Modifier.weight(1f))
            Row(verticalAlignment = Alignment.CenterVertically) {
                val dec = stringResource(R.string.cd_decrease)
                val inc = stringResource(R.string.cd_increase)
                TextBtn("−", Modifier.semantics { contentDescription = dec }) { onChange((value - 5).coerceAtLeast(min)) }
                Txt(stringResource(R.string.pause_option, value), Modifier.defaultMinSize(minWidth = 56.dp), weight = FontWeight.Bold, align = TextAlign.Center)
                TextBtn("+", Modifier.semantics { contentDescription = inc }) { onChange((value + 5).coerceAtMost(max)) }
            }
        }
        Segmented(PAUSES.map { stringResource(R.string.pause_option, it) }, PAUSES.indexOf(value), { onChange(PAUSES[it]) })
    }
}

@Composable
private fun SwitchRow(label: String, checked: Boolean, onChange: (Boolean) -> Unit) {
    Row(Modifier.fillMaxWidth().defaultMinSize(minHeight = 52.dp), horizontalArrangement = Arrangement.spacedBy(12.dp), verticalAlignment = Alignment.CenterVertically) {
        Txt(label, Modifier.weight(1f))
        AudioSwitch(checked, label, onChange)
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
