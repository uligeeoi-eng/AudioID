package com.audioid.app.diag

/** Minimal logging facade (comments/logs are English, 00 §0 rule 8). Never log audio; file names only at `d`. */
interface AppLog {
    fun e(tag: String, msg: String, t: Throwable? = null)
    fun w(tag: String, msg: String, t: Throwable? = null)
    fun i(tag: String, msg: String, t: Throwable? = null)
    fun d(tag: String, msg: String, t: Throwable? = null)
}

object NoopLog : AppLog {
    override fun e(tag: String, msg: String, t: Throwable?) = Unit
    override fun w(tag: String, msg: String, t: Throwable?) = Unit
    override fun i(tag: String, msg: String, t: Throwable?) = Unit
    override fun d(tag: String, msg: String, t: Throwable?) = Unit
}
