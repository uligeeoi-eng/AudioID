package com.audioid.app.diag

/** Silent [AppLog] for unit tests. */
object NoopLog : AppLog {
    override fun e(tag: String, msg: String, t: Throwable?) = Unit
    override fun w(tag: String, msg: String, t: Throwable?) = Unit
    override fun i(tag: String, msg: String, t: Throwable?) = Unit
    override fun d(tag: String, msg: String, t: Throwable?) = Unit
}
