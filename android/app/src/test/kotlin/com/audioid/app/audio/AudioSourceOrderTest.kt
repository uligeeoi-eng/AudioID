package com.audioid.app.audio

import android.media.MediaRecorder.AudioSource.MIC
import android.media.MediaRecorder.AudioSource.UNPROCESSED
import android.media.MediaRecorder.AudioSource.VOICE_RECOGNITION
import com.audioid.app.audio.AudioRecordSource.Companion.orderSources
import org.junit.Assert.assertEquals
import org.junit.Test

class AudioSourceOrderTest {
    @Test fun rawComesFirstByDefault() =
        assertEquals(listOf(UNPROCESSED, VOICE_RECOGNITION, MIC), orderSources(rawSupported = true, preferVoice = false))

    @Test fun theSwitchPutsVoiceRecognitionFirst() =
        assertEquals(listOf(VOICE_RECOGNITION, UNPROCESSED, MIC), orderSources(rawSupported = true, preferVoice = true))

    @Test fun withoutRawBothPositionsAreTheSame() {
        assertEquals(listOf(VOICE_RECOGNITION, MIC), orderSources(rawSupported = false, preferVoice = false))
        assertEquals(listOf(VOICE_RECOGNITION, MIC), orderSources(rawSupported = false, preferVoice = true))
    }
}
