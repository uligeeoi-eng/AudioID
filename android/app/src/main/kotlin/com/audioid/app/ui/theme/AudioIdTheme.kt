package com.audioid.app.ui.theme

import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.remember

/** `ui.theme` setting (00 §7.4): system / dark / light. */
enum class ThemeMode(val wire: String) {
    System("system"), Dark("dark"), Light("light");

    companion object { fun from(s: String?) = values().firstOrNull { it.wire == s } ?: System }
}

@Composable
fun AudioIdTheme(mode: ThemeMode, content: @Composable () -> Unit) {
    val dark = when (mode) {
        ThemeMode.System -> isSystemInDarkTheme()
        ThemeMode.Dark -> true
        ThemeMode.Light -> false
    }
    val c = if (dark) DarkPalette else LightPalette
    val scheme = remember(dark) {
        (if (dark) darkColorScheme() else lightColorScheme()).copy(
            background = c.bg, surface = c.sf, surfaceVariant = c.sf2, outline = c.ln,
            onBackground = c.tx, onSurface = c.tx, onSurfaceVariant = c.t2,
            primary = c.ac, onPrimary = c.on, error = c.er,
        )
    }
    CompositionLocalProvider(LocalAudioColors provides c) {
        MaterialTheme(colorScheme = scheme, typography = AudioTypography, content = content)
    }
}
