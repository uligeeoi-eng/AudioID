package com.audioid.app.app

import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import com.audioid.app.shell.Protocol

/** Intents that (re)open the Activity (03 §11). Extras: `open=history|listen|compile|…`, `resume_listen=true`. */
object AppIntents {
    const val EXTRA_OPEN = "open"
    const val EXTRA_RESUME_LISTEN = "resume_listen"

    private fun base(ctx: Context): Intent =
        Intent(ctx, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TOP)

    fun open(ctx: Context, screen: String): PendingIntent = PendingIntent.getActivity(
        ctx,
        10 + Protocol.SCREENS.indexOf(screen).coerceAtLeast(0),
        base(ctx).putExtra(EXTRA_OPEN, screen),
        PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
    )

    /** Tap on the "listening stopped" alert: the visible Activity itself restarts listening (03 §8.2). */
    fun resumeListen(ctx: Context): PendingIntent = PendingIntent.getActivity(
        ctx,
        99,
        base(ctx).putExtra(EXTRA_OPEN, "listen").putExtra(EXTRA_RESUME_LISTEN, true),
        PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
    )
}
