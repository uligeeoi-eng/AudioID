package com.audioid.app.ui.theme

import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.ReadOnlyComposable
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.graphics.Color

/**
 * Design tokens (01 §3). Neutral paper-grey surfaces; the "accent" is the ink itself (near-black in light, near-white in dark),
 * so the screens stay monochrome. Colour is kept for meaning only: ok / warn / err and the level meter.
 */
@Immutable
class AudioColors(
    val bg: Color, val sf: Color, val sf2: Color, val ln: Color,
    val tx: Color, val t2: Color,
    val ac: Color, val on: Color, val ok: Color, val wn: Color, val er: Color,
    val acb: Color, val acb2: Color, val okb: Color, val wnb: Color, val erb: Color,
    val dark: Boolean,
)

private fun palette(dark: Boolean): AudioColors =
    if (dark) {
        val ink = Color(0xFFE9ECE8); val ok = Color(0xFF7FC48A); val wn = Color(0xFFE0B24F); val er = Color(0xFFEE7A68)
        AudioColors(
            bg = Color(0xFF121413), sf = Color(0xFF1A1D1B), sf2 = Color(0xFF242826), ln = Color(0xFF343935),
            tx = ink, t2 = Color(0xFF9AA298),
            ac = ink, on = Color(0xFF121413), ok = ok, wn = wn, er = er,
            acb = ink.copy(alpha = .10f), acb2 = ink.copy(alpha = .05f),
            okb = ok.copy(alpha = .13f), wnb = wn.copy(alpha = .13f),
            erb = er.copy(alpha = .13f), dark = true,
        )
    } else {
        val ink = Color(0xFF151716); val ok = Color(0xFF2F7A3A); val wn = Color(0xFF9A6500); val er = Color(0xFFB3321F)
        AudioColors(
            bg = Color(0xFFECEDEA), sf = Color(0xFFF6F7F4), sf2 = Color(0xFFDFE1DC), ln = Color(0xFFC9CCC5),
            tx = ink, t2 = Color(0xFF565C55),
            ac = ink, on = Color(0xFFF6F7F4), ok = ok, wn = wn, er = er,
            acb = ink.copy(alpha = .08f), acb2 = ink.copy(alpha = .04f),
            okb = ok.copy(alpha = .11f), wnb = wn.copy(alpha = .12f),
            erb = er.copy(alpha = .09f), dark = false,
        )
    }

internal val DarkPalette = palette(true)
internal val LightPalette = palette(false)
val LocalAudioColors = staticCompositionLocalOf { DarkPalette }

/** Shortcut: `Ui.c.ac`, `Ui.c.sf`, ... */
object Ui {
    val c: AudioColors
        @Composable @ReadOnlyComposable get() = LocalAudioColors.current
}

