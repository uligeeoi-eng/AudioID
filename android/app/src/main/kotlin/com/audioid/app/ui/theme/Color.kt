package com.audioid.app.ui.theme

import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.ReadOnlyComposable
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.graphics.Color

/** Design tokens (01 §3): graphite neutrals, one teal accent for actions and selection, separate colours for states. */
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
        val ac = Color(0xFF3CC6BE); val ok = Color(0xFF8FCB5A); val wn = Color(0xFFE5B454); val er = Color(0xFFF2726F)
        AudioColors(
            bg = Color(0xFF0F1214), sf = Color(0xFF161A1D), sf2 = Color(0xFF1E2327), ln = Color(0xFF2B3237),
            tx = Color(0xFFE8ECEE), t2 = Color(0xFF97A3AA),
            ac = ac, on = Color(0xFF04201E), ok = ok, wn = wn, er = er,
            acb = ac.copy(alpha = .14f), acb2 = ac.copy(alpha = .06f),
            okb = ok.copy(alpha = .13f), wnb = wn.copy(alpha = .13f),
            erb = er.copy(alpha = .13f), dark = true,
        )
    } else {
        val ac = Color(0xFF0B7A75); val ok = Color(0xFF3F7D1E); val wn = Color(0xFF8F6200); val er = Color(0xFFC0392B)
        AudioColors(
            bg = Color(0xFFF4F6F6), sf = Color(0xFFFCFDFD), sf2 = Color(0xFFE9EDEE), ln = Color(0xFFD5DCDE),
            tx = Color(0xFF12181A), t2 = Color(0xFF53616A),
            ac = ac, on = Color(0xFFF4FCFB), ok = ok, wn = wn, er = er,
            acb = ac.copy(alpha = .11f), acb2 = ac.copy(alpha = .05f),
            okb = ok.copy(alpha = .11f), wnb = wn.copy(alpha = .11f),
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

