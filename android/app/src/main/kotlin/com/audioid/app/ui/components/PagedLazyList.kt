package com.audioid.app.ui.components

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import com.audioid.app.R
import com.audioid.app.ui.store.PageCache
import com.audioid.app.ui.theme.Ui

/**
 * LazyColumn over a [PageCache] (01 §7.1): `total` items, rows appear as their pages load (skeleton until then),
 * visible range drives page loading, scrolls to top when the cache is invalidated, error block with "Повторити".
 * The list has no header items, so list index == row index.
 */
@Composable
fun <T : Any> PagedLazyList(
    cache: PageCache<T>,
    keyOf: (T) -> Long,
    modifier: Modifier = Modifier,
    rowHeight: Dp = 64.dp,
    contentPadding: PaddingValues = PaddingValues(start = 20.dp, end = 20.dp, bottom = 20.dp),
    state: LazyListState = rememberLazyListState(),
    empty: @Composable () -> Unit = {},
    row: @Composable (index: Int, item: T) -> Unit,
) {
    val total by cache.total.collectAsState()
    val version by cache.version.collectAsState()
    val loaded by cache.loaded.collectAsState()
    val error by cache.error.collectAsState()
    val resets by cache.resets.collectAsState()

    LaunchedEffect(resets) { state.scrollToItem(0) }
    LaunchedEffect(state, cache) {
        snapshotFlow { state.layoutInfo.visibleItemsInfo.let { (it.firstOrNull()?.index ?: 0) to (it.lastOrNull()?.index ?: 0) } }
            .collect { (first, last) -> cache.ensure(first, last) }
    }
    // a page that just arrived must be requested for rows that are already on screen
    LaunchedEffect(version, total) {
        val v = state.layoutInfo.visibleItemsInfo
        cache.ensure(v.firstOrNull()?.index ?: 0, v.lastOrNull()?.index ?: 0)
    }

    if (loaded && total == 0 && !error) { Box(modifier) { empty() }; return }

    LazyColumn(modifier, state = state, contentPadding = contentPadding) {
        items(count = total, key = { i -> cache.get(i)?.let(keyOf) ?: -(i + 1L) }) { i ->
            val item = cache.get(i)
            if (item != null) row(i, item) else Skeleton(rowHeight)
        }
        if (error) item(key = Long.MIN_VALUE) {
            Row(Modifier.fillMaxWidth().padding(vertical = 16.dp), verticalAlignment = Alignment.CenterVertically) {
                Mut(stringResource(R.string.list_load_failed), Modifier.weight(1f))
                TextBtn(stringResource(R.string.action_retry), color = Ui.c.ac) { cache.retry() }
            }
        }
    }
}

@Composable
private fun Skeleton(height: Dp) {
    Box(Modifier.fillMaxWidth().height(height).padding(vertical = 4.dp).clip(com.audioid.app.ui.theme.AudioShapes.control).background(Ui.c.sf))
}
