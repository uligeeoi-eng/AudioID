package com.audioid.app.ui.theme

import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.ui.unit.dp

object AudioShapes {
    /** Radius scale: one step per kind of surface, not one radius for everything. */
    val small = RoundedCornerShape(8.dp)      // inline hit areas: icon and text buttons
    val control = RoundedCornerShape(12.dp)   // buttons, fields, banners, snackbars
    val row = RoundedCornerShape(16.dp)       // list rows
    val card = RoundedCornerShape(18.dp)      // grouped list ends
    val sheet = RoundedCornerShape(topStart = 24.dp, topEnd = 24.dp)
}
