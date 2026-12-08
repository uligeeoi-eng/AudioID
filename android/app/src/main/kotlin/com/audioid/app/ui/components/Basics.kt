package com.audioid.app.ui.components

import androidx.compose.animation.core.animateDpAsState
import androidx.compose.animation.core.tween
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.defaultMinSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.material3.minimumInteractiveComponentSize
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import com.audioid.app.R
import androidx.compose.ui.semantics.CollectionItemInfo
import androidx.compose.ui.semantics.collectionItemInfo
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.TextUnit
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.audioid.app.ui.theme.Geologica
import com.audioid.app.ui.theme.AudioShapes
import com.audioid.app.ui.theme.Ui

/** Chip colour roles. */
enum class Tone { Neutral, Accent, Ok, Warn, Err }

// ---------- text ----------
@Composable
fun Txt(
    text: String,
    modifier: Modifier = Modifier,
    size: TextUnit = 15.sp,
    weight: FontWeight = FontWeight.Normal,
    color: Color = Ui.c.tx,
    maxLines: Int = Int.MAX_VALUE,
    align: TextAlign? = null,
) {
    Text(
        text = text, modifier = modifier, color = color, fontSize = size, fontWeight = weight,
        maxLines = maxLines, textAlign = align, lineHeight = size * 1.3f,
        overflow = if (maxLines == 1) TextOverflow.Ellipsis else TextOverflow.Clip,
    )
}

/** Secondary 13sp text. */
@Composable
fun Mut(text: String, modifier: Modifier = Modifier, color: Color = Ui.c.t2, align: TextAlign? = null) =
    Txt(text, modifier, 13.sp, color = color, align = align)

@Composable
fun SectionTitle(text: String) {
    Text(
        text = text, color = Ui.c.t2, fontSize = 13.sp, fontWeight = FontWeight.Medium,
        modifier = Modifier.padding(start = 4.dp, top = 24.dp, bottom = 8.dp).semantics { heading() },
    )
}

@Composable
fun SubTitle(text: String) {
    Text(
        text = text, color = Ui.c.t2, fontSize = 13.sp, fontWeight = FontWeight.Medium,
        modifier = Modifier.padding(start = 4.dp, top = 16.dp, bottom = 8.dp).semantics { heading() },
    )
}

@Composable fun toneFg(t: Tone): Color = Ui.c.let {
    when (t) { Tone.Neutral -> it.t2; Tone.Accent -> it.ac; Tone.Ok -> it.ok; Tone.Warn -> it.wn; Tone.Err -> it.er }
}

@Composable fun toneBg(t: Tone): Color = Ui.c.let {
    when (t) { Tone.Neutral -> it.sf2; Tone.Accent -> it.acb; Tone.Ok -> it.okb; Tone.Warn -> it.wnb; Tone.Err -> it.erb }
}

// ---------- chips, bars, cards ----------
@Composable
fun Chip(text: String, tone: Tone, modifier: Modifier = Modifier) {
    // Only warnings and errors get a filled pill; other statuses are plain coloured text, so a long list stays calm.
    val filled = tone == Tone.Warn || tone == Tone.Err
    val frame = if (filled) Modifier.clip(CircleShape).background(toneBg(tone)).padding(horizontal = 8.dp, vertical = 2.dp) else Modifier
    Box(modifier.then(frame)) {
        Txt(text, size = 12.sp, weight = FontWeight.Medium, color = toneFg(tone), maxLines = 1)
    }
}

/** Chip with a 48dp touch target (e.g. "Повторити"). */
@Composable
fun ChipButton(text: String, tone: Tone, onClick: () -> Unit) {
    Box(
        Modifier.minimumInteractiveComponentSize().clip(CircleShape)
            .clickable(role = Role.Button, onClick = onClick),
        contentAlignment = Alignment.Center,
    ) { Chip(text, tone) }
}

/** Progress bar; [progress] is read in the draw phase so fast updates do not recompose the screen. */
@Composable
fun Bar(progress: () -> Float, modifier: Modifier = Modifier, color: Color = Ui.c.ac) {
    val track = Ui.c.sf2
    Box(
        modifier.fillMaxWidth().height(6.dp).clip(CircleShape).background(track).drawBehind {
            drawRect(color, size = Size(size.width * progress().coerceIn(0f, 1f), size.height))
        },
    )
}

/** Flat section with a hairline on top (mockup `.card`); the name is kept for its callers. */
@Composable
fun AudioCard(modifier: Modifier = Modifier, content: @Composable ColumnScope.() -> Unit) {
    val line = Ui.c.ln
    Column(
        modifier.fillMaxWidth()
            .drawBehind { drawLine(line, Offset.Zero, Offset(size.width, 0f), 1.dp.toPx()) }
            .padding(vertical = 16.dp),
        content = content,
    )
}

/** Plain leading icon: no tinted tile behind it, the tone alone marks the special "all songs" row. */
@Composable
fun Tile(icon: ImageVector, accent: Boolean = false) {
    val c = Ui.c
    Box(Modifier.size(28.dp), contentAlignment = Alignment.Center) {
        Icon(icon, null, tint = if (accent) c.ac else c.t2, modifier = Modifier.size(24.dp))
    }
}

@Composable
fun CheckCircle(on: Boolean) {
    val c = Ui.c
    Box(
        Modifier.size(22.dp).clip(CircleShape)
            .then(if (on) Modifier.background(c.ac) else Modifier.border(1.5.dp, c.t2, CircleShape)),
        contentAlignment = Alignment.Center,
    ) { if (on) Icon(Ic.Check, null, tint = c.on, modifier = Modifier.size(14.dp)) }
}

// ---------- header & buttons ----------
@Composable
fun Header(modifier: Modifier = Modifier, content: @Composable RowScope.() -> Unit) {
    Row(
        modifier.fillMaxWidth().heightIn(min = 64.dp).padding(horizontal = 20.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(8.dp),
        content = content,
    )
}

@Composable
fun HeaderTitle(text: String, modifier: Modifier = Modifier) =
    Txt(text, modifier.semantics { heading() }, 26.sp, FontWeight.Medium, maxLines = 1)

@Composable
fun IconBtn(
    icon: ImageVector,
    desc: String,
    modifier: Modifier = Modifier,
    tint: Color = Ui.c.tx,
    badge: Int = 0,
    label: String? = null,
    onClick: () -> Unit,
) {
    val c = Ui.c
    Box(
        modifier.defaultMinSize(minWidth = 48.dp, minHeight = 48.dp).clip(AudioShapes.small)
            .clickable(role = Role.Button, onClick = onClick)
            .padding(horizontal = if (label != null) 8.dp else 0.dp)
            .semantics(mergeDescendants = true) { contentDescription = desc },
        contentAlignment = Alignment.Center,
    ) {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
            Icon(icon, null, tint = tint, modifier = Modifier.size(24.dp))
            if (label != null) Txt(label, size = 14.sp, color = tint)
        }
        if (badge > 0) {
            Box(
                Modifier.align(Alignment.TopEnd).padding(top = 5.dp, end = 3.dp)
                    .defaultMinSize(minWidth = 17.dp, minHeight = 17.dp)
                    .clip(CircleShape).background(c.ac).padding(horizontal = 4.dp),
                contentAlignment = Alignment.Center,
            ) { Txt(badge.toString(), size = 10.sp, weight = FontWeight.Bold, color = c.on) }
        }
    }
}

@Composable
fun TextBtn(text: String, modifier: Modifier = Modifier, color: Color = Ui.c.tx, onClick: () -> Unit) {
    Box(
        modifier.defaultMinSize(minWidth = 48.dp, minHeight = 48.dp).clip(AudioShapes.small)
            .clickable(role = Role.Button, onClick = onClick).padding(horizontal = 10.dp),
        contentAlignment = Alignment.Center,
    ) { Txt(text, size = 14.sp, color = color, maxLines = 1) }
}

/** "Усі / Зняти" pill in selection headers. */
@Composable
fun PillBtn(icon: ImageVector, text: String, on: Boolean, desc: String, onClick: () -> Unit) {
    val c = Ui.c
    Row(
        Modifier.height(48.dp).clip(CircleShape).background(if (on) c.ac else c.acb)
            .clickable(role = Role.Button, onClick = onClick)
            .padding(start = 10.dp, end = 14.dp)
            .semantics(mergeDescendants = true) { contentDescription = desc },
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        Icon(icon, null, tint = if (on) c.on else c.ac, modifier = Modifier.size(20.dp))
        Txt(text, size = 14.sp, weight = FontWeight.SemiBold, color = if (on) c.on else c.ac)
    }
}

@Composable
fun SelectionHeader(
    count: Int,
    allOn: Boolean,
    onClose: () -> Unit,
    onAll: (() -> Unit)?,
    allTotal: Int? = null,
    trailing: @Composable () -> Unit,
) {
    Header {
        IconBtn(Ic.Close, stringResource(R.string.cd_cancel_selection), onClick = onClose)
        Txt(stringResource(R.string.selected_count, count), Modifier.weight(1f), 22.sp, FontWeight.SemiBold, maxLines = 1)
        if (onAll != null) PillBtn(Ic.All, if (allOn) stringResource(R.string.action_deselect) else if (allTotal != null) stringResource(R.string.action_all_count, allTotal) else stringResource(R.string.action_all), allOn, stringResource(R.string.cd_select_all), onAll)
        trailing()
    }
}

enum class BtnKind { Primary, Ghost, Danger }

@Composable
fun AudioButton(
    text: String,
    modifier: Modifier = Modifier,
    kind: BtnKind = BtnKind.Primary,
    enabled: Boolean = true,
    onClick: () -> Unit,
) {
    val c = Ui.c
    val (bg, fg) = when (kind) {
        BtnKind.Primary -> c.ac to c.on
        BtnKind.Ghost -> Color.Transparent to c.tx
        BtnKind.Danger -> Color.Transparent to c.er
    }
    val outline = when (kind) {
        BtnKind.Primary -> null
        BtnKind.Ghost -> c.ln
        BtnKind.Danger -> c.er.copy(alpha = .5f)
    }
    Box(
        modifier.height(48.dp).alpha(if (enabled) 1f else .4f).clip(AudioShapes.control).background(bg)
            .then(if (outline != null) Modifier.border(1.dp, outline, AudioShapes.control) else Modifier)
            .clickable(enabled = enabled, role = Role.Button, onClick = onClick).padding(horizontal = 22.dp),
        contentAlignment = Alignment.Center,
    ) { Txt(text, weight = FontWeight.SemiBold, color = fg, maxLines = 1) }
}

@Composable
fun Banner(text: String, action: String? = null, ok: Boolean = false, onAction: () -> Unit = {}) {
    val c = Ui.c
    Row(
        Modifier.fillMaxWidth().clip(AudioShapes.control).background(if (ok) c.okb else c.wnb)
            .padding(horizontal = 14.dp, vertical = 12.dp).semantics { contentDescription = text },
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        Txt(text, Modifier.weight(1f), 14.sp)
        if (action != null) {
            Box(
                Modifier.minimumInteractiveComponentSize().clip(RoundedCornerShape(8.dp))
                    .clickable(role = Role.Button, onClick = onAction),
                contentAlignment = Alignment.Center,
            ) { Txt(action, size = 14.sp, weight = FontWeight.SemiBold, color = c.ac, maxLines = 1) }
        }
    }
}

// ---------- inputs ----------
@Composable
fun AudioField(value: String, onChange: (String) -> Unit, placeholder: String, modifier: Modifier = Modifier, maxLen: Int = Int.MAX_VALUE) {
    val c = Ui.c
    val shape = AudioShapes.control
    BasicTextField(
        value = value,
        onValueChange = { if (it.length <= maxLen) onChange(it) },
        singleLine = true,
        textStyle = TextStyle(color = c.tx, fontSize = 15.sp, fontFamily = Geologica),
        cursorBrush = SolidColor(c.ac),
        modifier = modifier.fillMaxWidth(),
        decorationBox = { inner ->
            Box(
                Modifier.fillMaxWidth().height(48.dp).clip(shape).background(c.sf).border(1.dp, c.ln, shape)
                    .padding(horizontal = 16.dp),
                contentAlignment = Alignment.CenterStart,
            ) {
                if (value.isEmpty()) Txt(placeholder, color = c.t2, maxLines = 1)
                inner()
            }
        },
    )
}

@Composable
fun AudioSwitch(checked: Boolean, label: String, onChange: (Boolean) -> Unit) {
    val c = Ui.c
    val x by animateDpAsState(if (checked) 21.dp else 3.dp, tween(150), label = "thumb")
    Box(
        Modifier.minimumInteractiveComponentSize()
            .toggleable(value = checked, role = Role.Switch, onValueChange = onChange)
            .semantics { contentDescription = label },
    ) {
        Box(Modifier.size(46.dp, 28.dp).clip(CircleShape).background(if (checked) c.ac else c.sf2).border(1.dp, c.ln, CircleShape)) {
            Box(Modifier.offset(x, 3.dp).size(22.dp).shadow(2.dp, CircleShape).background(Color(0xFFFFFBF5), CircleShape))
        }
    }
}

@Composable
fun Segmented(options: List<String>, selected: Int, onSelect: (Int) -> Unit, modifier: Modifier = Modifier) {
    val c = Ui.c
    Row(
        modifier.fillMaxWidth().clip(RoundedCornerShape(12.dp)).background(c.sf2).padding(3.dp),
        horizontalArrangement = Arrangement.spacedBy(3.dp),
    ) {
        options.forEachIndexed { i, o ->
            val on = i == selected
            Box(
                Modifier.weight(1f).height(48.dp).clip(RoundedCornerShape(9.dp))
                    .then(if (on) Modifier.background(c.sf) else Modifier)
                    .selectable(selected = on, role = Role.RadioButton) { onSelect(i) },
                contentAlignment = Alignment.Center,
            ) {
                Txt(o, size = 13.sp, weight = if (on) FontWeight.SemiBold else FontWeight.Normal, color = if (on) c.tx else c.t2, maxLines = 1)
            }
        }
    }
}

/** Horizontally scrolling filter chips (Compile tabs). */
@Composable
fun FilterChip(text: String, on: Boolean, onClick: () -> Unit) {
    val c = Ui.c
    Box(
        Modifier.defaultMinSize(minHeight = 44.dp).clip(CircleShape)
            .background(if (on) c.acb else c.sf)
            .then(if (on) Modifier else Modifier.border(1.dp, c.ln, CircleShape))
            .selectable(selected = on, role = Role.Tab, onClick = onClick).padding(horizontal = 14.dp),
        contentAlignment = Alignment.Center,
    ) { Txt(text, size = 14.sp, weight = if (on) FontWeight.SemiBold else FontWeight.Normal, color = if (on) c.ac else c.t2, maxLines = 1) }
}

// ---------- list rows ----------
@OptIn(ExperimentalFoundationApi::class)
@Composable
fun ListRow(
    selected: Boolean,
    modifier: Modifier = Modifier,
    divider: Boolean = true,
    minHeight: Dp = 64.dp,
    rowIndex: Int? = null,
    stateText: String? = null,
    onClick: () -> Unit,
    onLongClick: (() -> Unit)? = null,
    content: @Composable RowScope.() -> Unit,
) {
    val c = Ui.c
    Row(
        modifier.fillMaxWidth().heightIn(min = minHeight)
            .background(if (selected) c.acb else Color.Transparent)
            .drawBehind {
                if (divider) drawLine(c.ln, Offset(16.dp.toPx(), size.height), Offset(size.width, size.height), 1.dp.toPx())
            }
            .combinedClickable(onClick = onClick, onLongClick = onLongClick)
            .semantics {
                this.selected = selected
                if (stateText != null) stateDescription = stateText
                if (rowIndex != null) collectionItemInfo = CollectionItemInfo(rowIndex, 1, 0, 1)
            }
            .padding(horizontal = 16.dp, vertical = 10.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(12.dp),
        content = content,
    )
}
