package com.audioid.app.audio

/** Source of 44.1 kHz mono PCM16. The shell never touches samples (03 §0). */
interface PcmSource {
    /** Opens and starts capturing. False if it could not be started. */
    fun start(): Boolean

    /** Blocking read of up to [n] samples into [buf]; returns the count, or a negative AudioRecord error. */
    fun read(buf: ShortArray, n: Int): Int
    fun stop()
    fun release()
}
