package com.audioid.app.audio

import android.annotation.SuppressLint
import android.content.Context
import android.media.AudioDeviceInfo
import android.media.AudioFormat
import android.media.AudioManager
import android.media.AudioRecord
import android.media.AudioRecordingConfiguration
import android.media.MediaRecorder
import android.media.audiofx.AcousticEchoCanceler
import android.media.audiofx.AudioEffect
import android.media.audiofx.AutomaticGainControl
import android.media.audiofx.NoiseSuppressor
import android.os.Handler
import android.os.Looper
import androidx.annotation.RequiresApi
import com.audioid.app.diag.AppLog
import com.audioid.app.system.ApiCaps

/**
 * Real microphone (D-09, 03 §7.2): `AudioRecord`, 44100 Hz mono PCM16, source UNPROCESSED → VOICE_RECOGNITION → MIC,
 * AGC/NS/AEC off, built-in mic preferred, silencing detection. RECORD_AUDIO must already be granted by the caller.
 */
class AudioRecordSource(
    private val ctx: Context,
    private val onSilenced: (Boolean) -> Unit,
    private val log: AppLog,
    private val preferVoice: Boolean = false,
) : PcmSource {

    private val audioManager = ctx.getSystemService(Context.AUDIO_SERVICE) as AudioManager
    private var record: AudioRecord? = null
    private val effects = ArrayList<AudioEffect>()
    private var callback: AudioManager.AudioRecordingCallback? = null
    @Volatile private var lastSilenced = false

    override fun start(): Boolean {
        val minBuf = AudioRecord.getMinBufferSize(RATE, CHANNEL, ENCODING)
        if (minBuf <= 0) {
            log.e(TAG, "getMinBufferSize=$minBuf")
            return false
        }
        val bufferBytes = maxOf(minBuf * 4, RATE * 2)
        val rawSupported = audioManager.getProperty(AudioManager.PROPERTY_SUPPORT_AUDIO_SOURCE_UNPROCESSED) == "true"
        for (source in orderSources(rawSupported, preferVoice)) {
            val r = tryCreate(source, bufferBytes) ?: continue
            record = r
            configure(r, source)
            log.i(TAG, "AudioRecord started, source=$source")
            return true
        }
        return false
    }

    override fun read(buf: ShortArray, n: Int): Int {
        val r = record ?: return AudioRecord.ERROR_DEAD_OBJECT
        return r.read(buf, 0, n, AudioRecord.READ_BLOCKING)
    }

    override fun stop() {
        try {
            record?.stop()
        } catch (_: IllegalStateException) {
            // already stopped
        }
    }

    override fun release() {
        callback?.let { runCatching { audioManager.unregisterAudioRecordingCallback(it) } }
        callback = null
        effects.forEach { runCatching { it.release() } }
        effects.clear()
        record?.let { runCatching { it.release() } }
        record = null
    }

    @SuppressLint("MissingPermission")   // RECORD_AUDIO is verified by ServiceController before the service starts
    private fun tryCreate(source: Int, bufferBytes: Int): AudioRecord? {
        val r = try {
            AudioRecord(source, RATE, CHANNEL, ENCODING, bufferBytes)
        } catch (e: Exception) {
            log.w(TAG, "AudioRecord source=$source failed", e)
            return null
        }
        return try {
            if (r.state != AudioRecord.STATE_INITIALIZED) {
                r.release()
                null
            } else {
                r.startRecording()
                if (r.recordingState != AudioRecord.RECORDSTATE_RECORDING) {
                    r.release()
                    null
                } else {
                    r
                }
            }
        } catch (e: Exception) {
            log.w(TAG, "AudioRecord source=$source did not start", e)
            runCatching { r.release() }
            null
        }
    }

    @SuppressLint("NewApi")   // Api29 is only reached behind ApiCaps.hasClientSilenced
    private fun configure(r: AudioRecord, source: Int) {
        val session = r.audioSessionId
        if (source != MediaRecorder.AudioSource.UNPROCESSED) {
            if (AutomaticGainControl.isAvailable()) AutomaticGainControl.create(session)?.let { it.enabled = false; effects += it }
            if (NoiseSuppressor.isAvailable()) NoiseSuppressor.create(session)?.let { it.enabled = false; effects += it }
            if (AcousticEchoCanceler.isAvailable()) AcousticEchoCanceler.create(session)?.let { it.enabled = false; effects += it }
        }
        // built-in mic, so that a Bluetooth headset does not hijack the input
        audioManager.getDevices(AudioManager.GET_DEVICES_INPUTS)
            .firstOrNull { it.type == AudioDeviceInfo.TYPE_BUILTIN_MIC }
            ?.let { r.setPreferredDevice(it) }

        // On API 28 there is no isClientSilenced: Rust detects zero samples instead (02 §9.2)
        if (ApiCaps.hasClientSilenced) {
            val cb = object : AudioManager.AudioRecordingCallback() {
                override fun onRecordingConfigChanged(configs: MutableList<AudioRecordingConfiguration>) {
                    val mine = configs.firstOrNull { it.clientAudioSessionId == session } ?: return
                    val silenced = Api29.isSilenced(mine)
                    if (silenced != lastSilenced) {
                        lastSilenced = silenced
                        onSilenced(silenced)
                    }
                }
            }
            audioManager.registerAudioRecordingCallback(cb, Handler(Looper.getMainLooper()))
            callback = cb
        }
    }

    @RequiresApi(29)
    private object Api29 {
        fun isSilenced(c: AudioRecordingConfiguration): Boolean = c.isClientSilenced
    }

    companion object {
        /** Sources in the order they are tried. [preferVoice] is the temporary comparison switch. */
        internal fun orderSources(rawSupported: Boolean, preferVoice: Boolean): List<Int> {
            val raw = if (rawSupported) listOf(MediaRecorder.AudioSource.UNPROCESSED) else emptyList()
            val voice = listOf(MediaRecorder.AudioSource.VOICE_RECOGNITION)
            return (if (preferVoice) voice + raw else raw + voice) + MediaRecorder.AudioSource.MIC
        }

        private const val TAG = "mic"
        const val RATE = 44_100
        private const val CHANNEL = AudioFormat.CHANNEL_IN_MONO
        private const val ENCODING = AudioFormat.ENCODING_PCM_16BIT
    }
}
