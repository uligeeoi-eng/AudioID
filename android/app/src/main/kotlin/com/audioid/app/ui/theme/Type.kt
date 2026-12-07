package com.audioid.app.ui.theme

import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.sp

/** Text scale (01 §3); sizes are in `sp`, so system font scale is respected. */
object AudioType {
    val title = TextStyle(fontSize = 22.sp, fontWeight = FontWeight.SemiBold)
    val hero = TextStyle(fontSize = 28.sp, fontWeight = FontWeight.SemiBold)
    val body = TextStyle(fontSize = 15.sp)
    val rowTitle = TextStyle(fontSize = 16.sp, fontWeight = FontWeight.Medium)
    val caption = TextStyle(fontSize = 13.sp)
}
