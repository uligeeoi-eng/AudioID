package com.audioid.app.ui.components

import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.graphics.vector.PathParser
import androidx.compose.ui.unit.dp

/** Stroke icons (24x24, 1.8 stroke) with the same paths as the approved mockup. Tint comes from `Icon(tint = …)`. */
private fun vec(name: String, d: String): ImageVector =
    ImageVector.Builder(
        name = name, defaultWidth = 24.dp, defaultHeight = 24.dp, viewportWidth = 24f, viewportHeight = 24f,
    ).addPath(
        pathData = PathParser().parsePathString(d).toNodes(),
        stroke = SolidColor(Color.Black),
        strokeLineWidth = 1.8f,
        strokeLineCap = StrokeCap.Round,
        strokeLineJoin = StrokeJoin.Round,
    ).build()

object Ic {
    val Dots by lazy { vec("dots", "M12 5h.01M12 12h.01M12 19h.01") }
    val All by lazy { vec("all", "M4 5h13v13H4zM8.5 11.5l2.5 2.5 4-5M8 21h13V8") }
    val Folder by lazy { vec("folder", "M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z") }
    val ChevR by lazy { vec("chevr", "M9 6l6 6-6 6") }
    val Trash by lazy { vec("trash", "M4 7h16M10 11v6M14 11v6M6 7l1 13h10l1-13M9 7V4h6v3") }
    val Note by lazy { vec("note", "M9 18V5l12-2v13M9 18a3 3 0 1 1-6 0 3 3 0 0 1 6 0zM21 16a3 3 0 1 1-6 0 3 3 0 0 1 6 0z") }
    val Lib by lazy { vec("lib", "M4 6h16M4 12h16M4 18h10") }
    val Settings by lazy { vec("settings", "M4 7h9M17 7h3M4 17h3M11 17h9M15 5v4M9 15v4") }
    val Hist by lazy { vec("hist", "M3 12a9 9 0 1 0 9-9 9 9 0 0 0-6.4 2.6L3 8M3 3v5h5M12 7v5l3 2") }
    val Back by lazy { vec("back", "M15 5l-7 7 7 7") }
    val Plus by lazy { vec("plus", "M12 5v14M5 12h14") }
    val Download by lazy { vec("download", "M12 3v12M7 10l5 5 5-5M5 21h14") }
    val Sort by lazy { vec("sort", "M7 4v16M3 16l4 4 4-4M17 20V4M13 8l4-4 4 4") }
    val Close by lazy { vec("close", "M6 6l12 12M18 6L6 18") }
    val Check by lazy { vec("check", "M5 12l5 5 9-10") }
    val Warn by lazy { vec("warn", "M12 3l10 18H2zM12 10v5M12 18h.01") }
    /** File outline with a slash: "source file not on this device" (neutral, not an error). */
    val FileOff by lazy { vec("fileoff", "M14 3H7a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2V8zM14 3v5h5M3 3l18 18") }
    val Stop by lazy { vec("stop", "M7 7h10v10H7z") }
}
