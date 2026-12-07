package com.audioid.app.ui.store

import androidx.compose.runtime.Immutable
import com.audioid.app.ui.model.CollectionCounts
import com.audioid.app.ui.model.CollectionRow
import com.audioid.app.ui.model.Flags
import com.audioid.app.ui.model.LibraryStats
import com.audioid.app.ui.model.ListenState
import com.audioid.app.ui.model.Match
import com.audioid.app.ui.model.Perms
import com.audioid.app.ui.model.QueueState
import com.audioid.app.ui.model.SettingsState
import com.audioid.app.ui.model.SystemInfo

/**
 * 01 §4. Fast streams (`queue.progress`, `listen.level`, live `confidence`/`listened_ms`) are NOT here:
 * leaf composables read them from `api.latest(...)` so progress never recomposes the screen or the list.
 */
@Immutable
data class AppState(
    val ready: Boolean = false,
    val protocol: Int = 0,
    val appVersion: String = "",
    val algoVersion: Int = 0,
    val androidApi: Int = 0,
    val perms: Perms = Perms(),
    val system: SystemInfo = SystemInfo(),
    val flags: Flags = Flags(),
    val warnings: Set<String> = emptySet(),
    val settings: SettingsState = SettingsState.EMPTY,
    val collections: List<CollectionRow> = emptyList(),
    val allTracks: CollectionCounts = CollectionCounts(),
    val stats: LibraryStats = LibraryStats.EMPTY,
    val queue: QueueState = QueueState.IDLE,
    val listen: ListenState = ListenState.IDLE,
    val libraryRev: Long = 0,
    val historyRev: Long = 0,
    val lastMatch: Match? = null,
)
