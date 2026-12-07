package com.audioid.app.saf

/** MP3 acceptance rule (D-21, 03 §6.1): `.mp3` extension OR MIME `audio/mpeg|audio/mp3`. Signature is verified by Rust. */
object Mp3Filter {
    fun accept(displayName: String?, mime: String?): Boolean {
        if (displayName != null && displayName.endsWith(".mp3", ignoreCase = true)) return true
        return mime != null && mime.lowercase() in MIMES
    }

    private val MIMES = setOf("audio/mpeg", "audio/mp3")
}
