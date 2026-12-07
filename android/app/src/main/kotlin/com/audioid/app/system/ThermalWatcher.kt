package com.audioid.app.system

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.os.BatteryManager
import android.os.PowerManager
import androidx.annotation.RequiresApi
import androidx.core.content.ContextCompat

enum class ThermalLevel(val wire: String) {
    NONE("none"), LIGHT("light"), MODERATE("moderate"), SEVERE("severe"), CRITICAL("critical");

    val isSevere: Boolean get() = this >= SEVERE
    val isCool: Boolean get() = this <= LIGHT
}

/** Pure mappings (JVM-testable). */
object ThermalMapping {
    /** `PowerManager.THERMAL_STATUS_*`: 0 none, 1 light, 2 moderate, 3 severe, ≥4 critical/emergency/shutdown. */
    fun fromStatus(status: Int): ThermalLevel = when {
        status <= 0 -> ThermalLevel.NONE
        status == 1 -> ThermalLevel.LIGHT
        status == 2 -> ThermalLevel.MODERATE
        status == 3 -> ThermalLevel.SEVERE
        else -> ThermalLevel.CRITICAL
    }

    /**
     * Android 9 has no Thermal API (03 §8.1): battery temperature in tenths of °C.
     * ≥ 42.0 ≡ SEVERE, ≤ 38.0 ≡ LIGHT; in between the previous severe state is kept (hysteresis), otherwise MODERATE.
     */
    fun fromBatteryTemp(tenthsC: Int, previous: ThermalLevel): ThermalLevel = when {
        tenthsC >= 420 -> ThermalLevel.SEVERE
        tenthsC <= 380 -> ThermalLevel.LIGHT
        previous.isSevere -> ThermalLevel.SEVERE
        else -> ThermalLevel.MODERATE
    }
}

/** Current thermal level and change notifications; Thermal API on 10+, battery temperature on 9. */
class ThermalWatcher(private val ctx: Context) {
    private val pm = ctx.getSystemService(Context.POWER_SERVICE) as PowerManager
    @Volatile private var batteryLevel = ThermalLevel.LIGHT

    fun current(): ThermalLevel =
        if (ApiCaps.hasThermalApi) ThermalMapping.fromStatus(pm.currentThermalStatus) else readBattery()

    /** Calls [listener] immediately with the current level, then on every change. Returns the unregister function. */
    fun register(listener: (ThermalLevel) -> Unit): () -> Unit {
        listener(current())
        return if (ApiCaps.hasThermalApi) Api29.register(ctx, pm, listener) else registerBattery(listener)
    }

    private fun readBattery(): ThermalLevel {
        val i = ctx.registerReceiver(null, IntentFilter(Intent.ACTION_BATTERY_CHANGED))
        val t = i?.getIntExtra(BatteryManager.EXTRA_TEMPERATURE, 0) ?: 0
        if (t > 0) batteryLevel = ThermalMapping.fromBatteryTemp(t, batteryLevel)
        return batteryLevel
    }

    private fun registerBattery(listener: (ThermalLevel) -> Unit): () -> Unit {
        val receiver = object : BroadcastReceiver() {
            private var last: ThermalLevel? = null
            override fun onReceive(context: Context, intent: Intent) {
                val t = intent.getIntExtra(BatteryManager.EXTRA_TEMPERATURE, 0)
                if (t <= 0) return
                val level = ThermalMapping.fromBatteryTemp(t, batteryLevel)
                batteryLevel = level
                if (level != last) {
                    last = level
                    listener(level)
                }
            }
        }
        ContextCompat.registerReceiver(ctx, receiver, IntentFilter(Intent.ACTION_BATTERY_CHANGED), ContextCompat.RECEIVER_NOT_EXPORTED)
        return { runCatching { ctx.unregisterReceiver(receiver) } }
    }

    /** Isolated so that API-29 classes are never touched on API 28. */
    @RequiresApi(29)
    private object Api29 {
        fun register(ctx: Context, pm: PowerManager, listener: (ThermalLevel) -> Unit): () -> Unit {
            val l = PowerManager.OnThermalStatusChangedListener { status -> listener(ThermalMapping.fromStatus(status)) }
            pm.addThermalStatusListener(ContextCompat.getMainExecutor(ctx), l)
            return { pm.removeThermalStatusListener(l) }
        }
    }
}
