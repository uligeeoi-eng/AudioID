package com.audioid.app.ui.components

import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.platform.LocalContext
import com.audioid.app.ui.i18n.Texts

@Composable
fun rememberTexts(): Texts {
    val ctx = LocalContext.current
    return remember(ctx) { Texts(ctx) }
}
