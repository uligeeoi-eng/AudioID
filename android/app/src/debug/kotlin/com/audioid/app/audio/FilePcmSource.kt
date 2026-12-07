package com.audioid.app.audio

/**
 * Debug/instrumented-test `PcmSource`: plays a 44.1 kHz mono PCM16 WAV instead of the microphone (03 §7.1, §14).
 * Install with `AppGraph.pcmSourceFactory = { _, _ -> FilePcmSource(bytes) }`. Not part of release builds.
 */
class FilePcmSource(wav: ByteArray, private val realtime: Boolean = true) : PcmSource {
    private val pcm: ShortArray = parse(wav)
    private var pos = 0
    @Volatile private var started = false

    override fun start(): Boolean {
        started = true
        return true
    }

    override fun read(buf: ShortArray, n: Int): Int {
        if (!started) return -1
        val count = minOf(n, pcm.size - pos)
        if (count <= 0) {
            // end of file: behave like a silent microphone
            if (realtime) Thread.sleep(n * 1000L / RATE)
            java.util.Arrays.fill(buf, 0, n, 0)
            return n
        }
        System.arraycopy(pcm, pos, buf, 0, count)
        pos += count
        if (realtime) Thread.sleep(count * 1000L / RATE)
        return count
    }

    override fun stop() {
        started = false
    }

    override fun release() = Unit

    private companion object {
        const val RATE = 44_100

        fun parse(b: ByteArray): ShortArray {
            require(b.size > 44 && String(b, 0, 4) == "RIFF") { "not a WAV file" }
            var p = 12
            while (p + 8 <= b.size) {
                val id = String(b, p, 4)
                val size = (b[p + 4].toInt() and 0xff) or ((b[p + 5].toInt() and 0xff) shl 8) or
                    ((b[p + 6].toInt() and 0xff) shl 16) or ((b[p + 7].toInt() and 0xff) shl 24)
                if (id == "data") {
                    val len = minOf(size, b.size - (p + 8)) / 2
                    return ShortArray(len) { i ->
                        val o = p + 8 + i * 2
                        ((b[o].toInt() and 0xff) or (b[o + 1].toInt() shl 8)).toShort()
                    }
                }
                p += 8 + size + (size and 1)
            }
            error("no data chunk")
        }
    }
}
