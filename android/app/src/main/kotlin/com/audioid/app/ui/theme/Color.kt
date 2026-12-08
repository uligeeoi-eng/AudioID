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
    val dark: Boolean,
)

private fun palette(dark: Boolean): AudioColors =
    if (dark) {
        val ac = Color(0xFFE8B76A); val ok = Color(0xFFA5CF86); val er = Color(0xFFF28B76)
        AudioColors(
            bg = Color(0xFF14110F), sf = Color(0xFF1E1A17), sf2 = Color(0xFF2A2420),
            ln = Color(0xFFFFECD6).copy(alpha = .11f), tx = Color(0xFFF2EAE0), t2 = Color(0xFFA89C90),
            ac = ac, on = Color(0xFF1A1100), ok = ok, wn = ac, er = er,
            acb = ac.copy(alpha = .14f), acb2 = ac.copy(alpha = .06f),
            okb = ok.copy(alpha = .13f), wnb = ac.copy(alpha = .09f),
            erb = er.copy(alpha = .13f), dark = true,
        )
    } else {
        val ac = Color(0xFF8A5A14); val ok = Color(0xFF3F6B22); val er = Color(0xFFB3361F)
        AudioColors(
            bg = Color(0xFFEDEEEC), sf = Color(0xFFFAFAF8), sf2 = Color(0xFFE0E1DD),
            ln = Color(0xFF1B1714).copy(alpha = .13f), tx = Color(0xFF1B1714), t2 = Color(0xFF5E564F),
            ac = ac, on = Color(0xFFFFFFFF), ok = ok, wn = ac, er = er,
            acb = ac.copy(alpha = .11f), acb2 = ac.copy(alpha = .05f),
            okb = ok.copy(alpha = .11f), wnb = ac.copy(alpha = .08f),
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

