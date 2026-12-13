package com.audioid.app.ui.store

import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Semaphore
import kotlinx.coroutines.sync.withPermit

data class PageResult<T>(val total: Int, val rows: List<T>)

/**
 * Paged row cache for `PagedLazyList` (01 §7.1): pages of 100, LRU of 8 pages, at most 2 requests in flight,
 * no duplicate request for a page, `total` refreshed from every response, stale-while-revalidate invalidation.
 * [loader] returns null on failure (the list then shows a "Повторити" block).
 *
 * A list that is not on screen is [setActive] false: [invalidate] and [markStale] only remember that a reload is due
 * (invalidate is the stronger one) and [setActive] true runs it once, so hidden lists send no requests.
 */
class PageCache<T>(
    private val scope: CoroutineScope,
    private val idOf: (T) -> Long,
    val pageSize: Int = 100,
    private val maxPages: Int = 8,
    private val staleDebounceMs: Long = 250,
    startActive: Boolean = true,
    private val loader: suspend (offset: Int, limit: Int) -> PageResult<T>?,
) {
    private val lock = Any()
    private val pages = object : LinkedHashMap<Int, List<T>>(16, 0.75f, true) {
        override fun removeEldestEntry(eldest: MutableMap.MutableEntry<Int, List<T>>?): Boolean = size > maxPages
    }
    private val inFlight = HashSet<Int>()
    private val permits = Semaphore(2)
    private var gen = 0
    private var rangeFirst = 0
    private var rangeLast = 0
    private var staleJob: Job? = null
    private var active = startActive
    private var reloadDue = false
    private var staleDue = false

    private val _total = MutableStateFlow(0)
    private val _version = MutableStateFlow(0L)
    private val _error = MutableStateFlow(false)
    private val _loaded = MutableStateFlow(false)
    private val _resets = MutableStateFlow(0)

    val total: StateFlow<Int> = _total.asStateFlow()
    /** Bumped whenever cached rows change; composables read it to refresh visible rows. */
    val version: StateFlow<Long> = _version.asStateFlow()
    val error: StateFlow<Boolean> = _error.asStateFlow()
    /** True after the first page of the current query has arrived (distinguishes "loading" from "empty"). */
    val loaded: StateFlow<Boolean> = _loaded.asStateFlow()
    /** Bumped on [invalidate]; the list scrolls to the top when it changes. */
    val resets: StateFlow<Int> = _resets.asStateFlow()

    /** Row at [index] if its page is loaded, else null (a skeleton is shown). */
    fun get(index: Int): T? = synchronized(lock) { pages[index / pageSize]?.getOrNull(index % pageSize) }

    /** Called with the visible range; loads the missing pages in it ± 1 page. */
    fun ensure(first: Int, last: Int) {
        val need = ArrayList<Int>()
        synchronized(lock) {
            rangeFirst = first.coerceAtLeast(0)
            rangeLast = last.coerceAtLeast(rangeFirst)
            val totalPages = if (_loaded.value) ((_total.value + pageSize - 1) / pageSize).coerceAtLeast(1) else 1
            val from = (rangeFirst / pageSize - 1).coerceAtLeast(0)
            val to = (rangeLast / pageSize + 1).coerceAtMost(totalPages - 1)
            for (p in from..to) if (!pages.containsKey(p) && p !in inFlight) need.add(p)
        }
        need.forEach { fetch(it) }
    }

    /** The list became visible (true) or hidden (false); showing it runs the reload that was postponed, once. */
    fun setActive(active: Boolean) {
        val reload: Boolean
        val stale: Boolean
        synchronized(lock) {
            this.active = active
            reload = active && reloadDue
            stale = active && staleDue && !reloadDue
            if (active) { reloadDue = false; staleDue = false }
        }
        if (reload) invalidate() else if (stale) markStale()
    }

    /** Query/sort/filter/collection changed: drop everything and load the first page. */
    fun invalidate() {
        synchronized(lock) {
            if (!active) { reloadDue = true; return }
            gen++
            pages.clear(); inFlight.clear()
            rangeFirst = 0; rangeLast = 0
            _total.value = 0; _loaded.value = false; _error.value = false
            _version.value++
            _resets.value++
        }
        fetch(0)
    }

    /** `libraryRev`/`historyRev` changed: keep old rows, reload only the visible pages (debounced). */
    fun markStale() {
        synchronized(lock) { if (!active) { staleDue = true; return } }
        staleJob?.cancel()
        staleJob = scope.launch {
            delay(staleDebounceMs)
            val visible = synchronized(lock) {
                if (!active) { staleDue = true; return@synchronized null }   // hidden while waiting: reload when shown
                val from = rangeFirst / pageSize
                val to = rangeLast / pageSize
                pages.keys.retainAll((from..to).toSet())   // off-screen pages reload lazily when scrolled to
                (from..to).toList()
            }
            visible?.forEach { fetch(it) }
        }
    }

    fun retry() {
        _error.value = false
        fetch(rangeFirst / pageSize)
    }

    /** `queue.item`: update one row by id without a request. */
    fun updateRow(id: Long, f: (T) -> T) {
        synchronized(lock) {
            var changed = false
            for ((p, rows) in pages.entries.toList()) {
                val i = rows.indexOfFirst { idOf(it) == id }
                if (i >= 0) {
                    pages[p] = rows.toMutableList().also { it[i] = f(rows[i]) }
                    changed = true
                }
            }
            if (changed) _version.value++
        }
    }

    private fun fetch(page: Int) {
        val g: Int
        synchronized(lock) {
            if (page in inFlight) return
            inFlight.add(page)
            g = gen
        }
        scope.launch {
            val r = permits.withPermit { loader(page * pageSize, pageSize) }
            synchronized(lock) {
                if (g != gen) return@synchronized
                inFlight.remove(page)
                if (r == null) {
                    _error.value = true
                } else {
                    pages[page] = r.rows
                    _total.value = r.total
                    _loaded.value = true
                    _error.value = false
                    _version.value++
                }
            }
        }
    }
}
