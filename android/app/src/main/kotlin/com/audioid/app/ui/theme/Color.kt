package com.audioid.app.ui.theme

import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.ReadOnlyComposable
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.graphics.Color

/** Design tokens taken from the approved mockup (dark is the default look). */
@Immutable
class AudioColors(
    val bg: Color, val sf: Color, val sf2: Color, val ln: Color,
    val tx: Color, val t2: Color,
    val ac: Color, val on: Color, val ok: Color, val wn: Color, val er: Color,
    val acb: Color, val acb2: Color, val okb: Color, val wnb: Color, val erb: Color,
    val glow: Color, val dark: Boolean,
)

private fun palette(dark: Boolean): AudioColors =
    if (dark) {
        val ac = Color(0xFF7B93FF); val ok = Color(0xFF5CC9A0)
        val wn = Color(0xFFE6B96C); val er = Color(0xFFF08582)
        AudioColors(
            bg = Color(0xFF0B0E13), sf = Color(0xFF141922), sf2 = Color(0xFF1C2330),
            ln = Color.White.copy(alpha = .07f), tx = Color(0xFFEDF0F6), t2 = Color(0xFF8F9AAB),
            ac = ac, on = Color(0xFF0B1020), ok = ok, wn = wn, er = er,
            acb = ac.copy(alpha = .15f), acb2 = ac.copy(alpha = .06f),
            okb = ok.copy(alpha = .14f), wnb = wn.copy(alpha = .14f), erb = er.copy(alpha = .14f),
            glow = ac.copy(alpha = .38f), dark = true,
        )
    } else {
        val ac = Color(0xFF3F63F0); val ok = Color(0xFF13805A)
        val wn = Color(0xFF8A5F0A); val er = Color(0xFFC0332E)
        AudioColors(
            bg = Color(0xFFEBEEF5), sf = Color(0xFFFFFFFF), sf2 = Color(0xFFE4E8F1),
            ln = Color(0xFF101828).copy(alpha = .07f), tx = Color(0xFF101828), t2 = Color(0xFF566074),
            ac = ac, on = Color.White, ok = ok, wn = wn, er = er,
            acb = ac.copy(alpha = .11f), acb2 = ac.copy(alpha = .05f),
            okb = ok.copy(alpha = .11f), wnb = wn.copy(alpha = .12f), erb = er.copy(alpha = .09f),
            glow = ac.copy(alpha = .28f), dark = false,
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

