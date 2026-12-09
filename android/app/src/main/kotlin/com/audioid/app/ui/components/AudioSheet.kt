package com.audioid.app.ui.components

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.defaultMinSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.audioid.app.R
import com.audioid.app.ui.theme.AudioShapes
import com.audioid.app.ui.theme.Ui

/** One action row of a [MenuSheet]. */
data class MenuAction(val text: String, val sub: String = "", val tone: Tone? = null, val onClick: () -> Unit)

/** Bottom sheet container (01 §7.2). Content scrolls; respects the navigation bar. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun AudioSheet(onDismiss: () -> Unit, content: @Composable () -> Unit) {
    val c = Ui.c
    ModalBottomSheet(
        onDismissRequest = onDismiss,
        sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true),
        containerColor = c.sf, contentColor = c.tx, shape = AudioShapes.sheet,
        scrimColor = Color(0xFF05080E).copy(alpha = .55f),
    ) {
        Column(
            Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).navigationBarsPadding()
                .padding(start = 20.dp, end = 20.dp, bottom = 18.dp),
            verticalArrangement = Arrangement.spacedBy(10.dp),
        ) { content() }
    }
}

@Composable
fun SheetTitle(text: String) = Txt(text, size = 20.sp, weight = FontWeight.SemiBold)

/** Menu of actions; choosing one closes the sheet first, then runs the action. */
@Composable
fun MenuSheet(title: String, items: List<MenuAction>, onDismiss: () -> Unit, hint: String = "") {
    AudioSheet(onDismiss) {
        if (title.isNotBlank()) SheetTitle(title)
        items.forEach { item ->
            Column(
                Modifier.fillMaxWidth().defaultMinSize(minHeight = 54.dp)
                    .clickable(role = Role.Button) { onDismiss(); item.onClick() }
                    .padding(horizontal = 4.dp, vertical = 8.dp),
                verticalArrangement = Arrangement.Center,
            ) {
                Txt(item.text, size = 16.sp, color = item.tone?.let { toneFg(it) } ?: Ui.c.tx)
                if (item.sub.isNotEmpty()) Mut(item.sub, Modifier.padding(top = 2.dp))
            }
        }
        if (hint.isNotEmpty()) Mut(hint, Modifier.padding(4.dp))
    }
}

/** Result / information sheet with buttons (primary first). */
@Composable
fun InfoSheet(
    title: String,
    onDismiss: () -> Unit,
    lines: List<String> = emptyList(),
    strong: String? = null,
    notice: String? = null,
    noticeOk: Boolean = false,
    details: Pair<String, String>? = null,
    primary: String = stringResource(R.string.action_done),
    onPrimary: () -> Unit = onDismiss,
    secondary: String? = null,
    onSecondary: () -> Unit = onDismiss,
) {
    AudioSheet(onDismiss) {
        SheetTitle(title)
        strong?.let { Txt(it, size = 16.sp, weight = FontWeight.Medium) }
        lines.forEach { Mut(it) }
        notice?.let { Banner(it, ok = noticeOk) }
        details?.let { (head, body) ->
            var open by rememberSaveable { mutableStateOf(false) }
            Column(Modifier.clickable(role = Role.Button) { open = !open }.padding(vertical = 6.dp)) {
                Mut((if (open) "▾ " else "▸ ") + head)
                if (open) Mut(body, Modifier.padding(top = 4.dp))
            }
        }
        AudioButton(primary, Modifier.fillMaxWidth()) { onDismiss(); onPrimary() }
        if (secondary != null) AudioButton(secondary, Modifier.fillMaxWidth(), BtnKind.Ghost) { onDismiss(); onSecondary() }
    }
}

/** Confirmation (01 §7.2): destructive action on the left of the dialog, cancel on the right. */
@Composable
fun ConfirmDialog(title: String, text: String, confirm: String, onConfirm: () -> Unit, onDismiss: () -> Unit) {
    val c = Ui.c
    AlertDialog(
        onDismissRequest = onDismiss, containerColor = c.sf, titleContentColor = c.tx, textContentColor = c.t2,
        title = { Txt(title, size = 20.sp, weight = FontWeight.SemiBold) },
        text = { Mut(text) },
        confirmButton = { TextBtn(confirm, color = c.er) { onDismiss(); onConfirm() } },
        dismissButton = { TextBtn(stringResource(R.string.action_cancel), color = c.t2, onClick = onDismiss) },
    )
}

/**
 * Name input (new / rename library). [onSubmit] returns an error text to show inline (e.g. name exists),
 * or null when it succeeded and the dialog should close.
 */
@Composable
fun NameDialog(
    title: String,
    initial: String,
    confirm: String,
    onDismiss: () -> Unit,
    onSubmit: suspend (String) -> String?,
) {
    val c = Ui.c
    var text by rememberSaveable { mutableStateOf(initial) }
    var error by rememberSaveable { mutableStateOf("") }
    var submit by rememberSaveable { mutableStateOf(0) }
    val tooShort = stringResource(R.string.name_length_error)
    LaunchedEffect(submit) {
        if (submit == 0) return@LaunchedEffect
        val t = text.trim()
        if (t.isEmpty() || t.length > 60) { error = tooShort; return@LaunchedEffect }
        val e = onSubmit(t)
        if (e == null) onDismiss() else error = e
    }
    AlertDialog(
        onDismissRequest = onDismiss, containerColor = c.sf,
        title = { Txt(title, size = 20.sp, weight = FontWeight.SemiBold) },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                AudioField(text, { text = it; error = "" }, stringResource(R.string.library_name_hint), maxLen = 60)
                if (error.isNotEmpty()) Mut(error, color = c.er)
            }
        },
        confirmButton = { TextBtn(confirm, color = c.ac) { submit++ } },
        dismissButton = { TextBtn(stringResource(R.string.action_cancel), color = c.t2, onClick = onDismiss) },
    )
}
