package com.audioid.app.ui.theme

import androidx.compose.material3.Typography
import androidx.compose.ui.text.ExperimentalTextApi
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.Font
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontVariation
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.sp
import com.audioid.app.R

/** Geologica (variable font, OFL) as in the mockup. */
@OptIn(ExperimentalTextApi::class)
val Geologica = FontFamily(
    listOf(FontWeight.Light, FontWeight.Normal, FontWeight.Medium, FontWeight.SemiBold, FontWeight.Bold).map {
        Font(R.font.geologica, it, variationSettings = FontVariation.Settings(FontVariation.weight(it.weight)))
    },
)

/** Every Material style uses Geologica, so dialogs, menus and snackbars match the screens. */
internal val AudioTypography = Typography().run {
    copy(
        displayLarge = displayLarge.copy(fontFamily = Geologica),
        displayMedium = displayMedium.copy(fontFamily = Geologica),
        displaySmall = displaySmall.copy(fontFamily = Geologica),
        headlineLarge = headlineLarge.copy(fontFamily = Geologica),
        headlineMedium = headlineMedium.copy(fontFamily = Geologica),
        headlineSmall = headlineSmall.copy(fontFamily = Geologica),
        titleLarge = titleLarge.copy(fontFamily = Geologica),
        titleMedium = titleMedium.copy(fontFamily = Geologica),
        titleSmall = titleSmall.copy(fontFamily = Geologica),
        bodyLarge = bodyLarge.copy(fontFamily = Geologica, letterSpacing = 0.sp),
        bodyMedium = bodyMedium.copy(fontFamily = Geologica),
        bodySmall = bodySmall.copy(fontFamily = Geologica),
        labelLarge = labelLarge.copy(fontFamily = Geologica),
        labelMedium = labelMedium.copy(fontFamily = Geologica),
        labelSmall = labelSmall.copy(fontFamily = Geologica),
    )
}

/** Text scale (01 §3): five sizes with a role each; sizes are in `sp`, so the system font scale is respected. */
object AudioType {
    val caption = TextStyle(fontSize = 13.sp)                                  // secondary lines, segments, nav labels
    val body = TextStyle(fontSize = 15.sp)                                     // default text, banners
    val rowTitle = TextStyle(fontSize = 16.sp, fontWeight = FontWeight.Medium) // list rows, buttons
    val title = TextStyle(fontSize = 20.sp, fontWeight = FontWeight.Medium)    // recognised track, dialogs
    val hero = TextStyle(fontSize = 26.sp, fontWeight = FontWeight.Medium)     // screen titles
}
