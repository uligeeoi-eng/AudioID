package com.audioid.app.ui.theme

import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.ui.unit.dp

object AudioShapes {
    /** Radius scale: one step per kind of surface, not one radius for everything. */
    val small = RoundedCornerShape(6.dp)      // inline hit areas: icon and text buttons, segments inside a track
    val control = RoundedCornerShape(10.dp)   // buttons, fields, banners, snackbars, segmented tracks
    val sheet = RoundedCornerShape(topStart = 16.dp, topEnd = 16.dp)
}
