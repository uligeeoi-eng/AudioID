package com.audioid.app.ui

import com.audioid.app.fake.Scenario
import com.audioid.app.ui.model.ListenRun
import com.audioid.app.ui.model.QueueRun
import com.audioid.app.ui.model.SelectionState
import com.audioid.app.ui.model.TrackStatus
import com.audioid.app.ui.screens.compile.CompileTab
import com.audioid.app.ui.screens.compile.CompileViewModel
import com.audioid.app.ui.screens.history.HistoryViewModel
import com.audioid.app.ui.screens.library.LibFilter
import com.audioid.app.ui.screens.library.LibView
import com.audioid.app.ui.screens.library.LibraryViewModel
import com.audioid.app.ui.screens.listen.ListenPrompt
import com.audioid.app.ui.screens.listen.ListenViewModel
import com.audioid.app.ui.screens.settings.SettingsViewModel
import kotlinx.coroutines.delay
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class ViewModelsTest {
    // ---------------- Listen ----------------
    @Test fun listenStartsAndStops() = runTest {
        val r = Rig(fast(60)).boot(); val vm = ListenViewModel(r.store)
        vm.toggle()
        awaitUntil { r.store.state.value.listen.state == ListenRun.Listening }
        awaitUntil(what = "session has a match") { vm.session.value.isNotEmpty() }
        awaitUntil(what = "last history") { vm.lastHistory.value != null }
        vm.toggle()
        awaitUntil { r.store.state.value.listen.state == ListenRun.Idle }
        r.close()
    }

    @Test fun listenPermissionFlows() = runTest {
        val denied = Rig(fast(60).copy(perm = "denied")).boot(); val d = ListenViewModel(denied.store)
        d.toggle(); assertEquals(ListenPrompt.MicExplain, d.prompt.value)
        d.allowMic(); delay(100); assertEquals(ListenPrompt.None, d.prompt.value); assertEquals(ListenRun.Idle, denied.store.state.value.listen.state)
        denied.close()
        val blocked = Rig(fast(60).copy(perm = "blocked")).boot(); val b = ListenViewModel(blocked.store)
        b.toggle(); b.allowMic(); awaitUntil { b.prompt.value == ListenPrompt.MicBlocked }
        blocked.close()
        val ask = Rig(fast(60).copy(perm = "denied", androidApi = 28)).boot()   // grant through request
        ask.close()
    }

    @Test fun listenNoIndexAndNotificationHint() = runTest {
        val empty = Rig(fast(0)).boot(); val e = ListenViewModel(empty.store)
        e.toggle(); awaitUntil { e.prompt.value == ListenPrompt.NoIndex }; empty.close()
        val api33 = Rig(fast(60).copy(androidApi = 33)).boot(); val v = ListenViewModel(api33.store)
        v.toggle(); assertEquals(ListenPrompt.NotificationHint, v.prompt.value)    // first run on 13+
        v.skipNotifications(); awaitUntil { api33.store.state.value.listen.state == ListenRun.Listening }
        api33.close()
    }

    // ---------------- Library ----------------
    @Test fun libraryNavigationFilterSortSearch() = runTest {
        val r = Rig(fast(300)).boot(); val vm = LibraryViewModel(r.store); vm.cache.setActive(true)
        assertTrue(vm.ui.value.isRoot)
        vm.openAll(); awaitUntil { vm.cache.loaded.value }
        assertEquals(300, vm.cache.total.value)
        vm.setFilter(LibFilter.Failed); awaitUntil { vm.cache.loaded.value && vm.cache.total.value < 300 }
        vm.cache.ensure(0, 10); awaitUntil { vm.cache.get(0) != null || vm.cache.total.value == 0 }
        for (i in 0 until minOf(10, vm.cache.total.value)) assertEquals(TrackStatus.Failed, vm.cache.get(i)?.status)
        vm.setFilter(LibFilter.All); vm.setQuery("Пісня_0002")
        awaitUntil { vm.cache.loaded.value && vm.cache.total.value == 1 }
        // search from root switches to a global list
        vm.back(); vm.back(); assertTrue(vm.ui.value.isRoot)
        vm.setQuery("track_0001"); assertFalse(vm.ui.value.isRoot)
        awaitUntil { vm.cache.loaded.value && vm.cache.total.value == 1 }
        r.close()
    }

    @Test fun libraryAllMatchingSelectionIsSentAsFilter() = runTest {
        val r = Rig(fast(500)).boot(); val vm = LibraryViewModel(r.store); vm.cache.setActive(true)
        vm.openAll(); vm.setFilter(LibFilter.Compiled); awaitUntil { vm.cache.loaded.value }
        vm.toggleAll()
        assertTrue(vm.ui.value.selection is SelectionState.AllMatching)
        val total = vm.cache.total.value
        assertEquals(total, vm.selectedCount())
        vm.cache.ensure(0, 5); awaitUntil { vm.cache.get(0) != null }
        vm.toggle(vm.cache.get(0)!!.id); assertEquals(total - 1, vm.selectedCount())
        // create a library and add everything selected (except the toggled row) in one command
        assertNull(vm.addToNewCollection("Усе скомпільоване"))
        awaitUntil(what = "collection filled") {
            r.store.state.value.collections.any { it.name == "Усе скомпільоване" && it.trackCount == total - 1 }
        }
        assertNull(vm.ui.value.selection)
        r.close()
    }

    @Test fun libraryCollectionCrudErrors() = runTest {
        val r = Rig(fast(60)).boot(); val vm = LibraryViewModel(r.store)
        assertNull(vm.createCollection("Нова").error)
        assertEquals("E_NAME_EXISTS", vm.createCollection("нова").error?.code)
        val id = awaitValue { r.store.state.value.collections.firstOrNull { it.name == "Нова" }?.id }
        assertNull(vm.renameCollection(id, "Інша"))
        vm.openCollection(id); assertEquals(LibView.Named(id), vm.ui.value.view)
        vm.deleteCollection(id, withTracks = false)
        awaitUntil { vm.ui.value.isRoot }
        awaitUntil { r.store.state.value.collections.none { it.id == id } }
        r.close()
    }

    @Test fun libraryPickDoesNotAutoQueueAndCompileNewDoes() = runTest {
        val r = Rig(fast(30)).boot(); val vm = LibraryViewModel(r.store)
        vm.pick("files")
        awaitUntil(what = "pick result") { vm.ui.value.pickResult != null }
        assertEquals(19, vm.ui.value.pickResult!!.added)
        delay(150)
        assertEquals("pick must not start compilation by itself", QueueRun.Idle, r.store.state.value.queue.state)
        assertEquals(0, r.store.state.value.queue.remaining)
        vm.compileNew()
        awaitUntil(what = "queue ran for the new songs") { r.store.state.value.queue.total >= 19 }
        r.close()
    }

    // ---------------- Compile ----------------
    @Test fun compileTabsAndControls() = runTest {
        val r = Rig(fast(80).copy(queued = 6)).boot(); val vm = CompileViewModel(r.store); vm.cache.setActive(true)
        awaitUntil { vm.cache.loaded.value }
        assertEquals(6, vm.cache.total.value)
        vm.selectTab(CompileTab.Failed); awaitUntil { vm.cache.loaded.value }
        vm.selectTab(CompileTab.Queued); awaitUntil { vm.cache.loaded.value && vm.cache.total.value == 6 }
        vm.start(); awaitUntil { r.store.state.value.queue.state == QueueRun.Running }
        vm.pause(); awaitUntil { r.store.state.value.queue.state == QueueRun.Paused || r.store.state.value.queue.state == QueueRun.Idle }
        r.close()
    }

    @Test fun compileRemoveFromQueueAndSelectionOnlyOnQueuedTab() = runTest {
        val r = Rig(fast(80).copy(queued = 5)).boot(); val vm = CompileViewModel(r.store); vm.cache.setActive(true)
        awaitUntil { vm.cache.loaded.value }; vm.cache.ensure(0, 5); awaitUntil { vm.cache.get(0) != null }
        val id = vm.cache.get(0)!!.id
        vm.enterSelection(id); assertNotNull(vm.ui.value.selection)
        vm.removeFromQueue()
        awaitUntil { r.store.state.value.queue.remaining == 4 }
        vm.selectTab(CompileTab.Compiled); vm.enterSelection(1); assertNull(vm.ui.value.selection)
        r.close()
    }

    // ---------------- History ----------------
    @Test fun historySearchDeleteClear() = runTest {
        val r = Rig(fast(60)).boot(); val l = ListenViewModel(r.store)
        l.toggle(); awaitUntil { l.session.value.isNotEmpty() }; l.toggle()
        val vm = HistoryViewModel(r.store); vm.cache.setActive(true)
        awaitUntil { vm.cache.loaded.value && vm.cache.total.value >= 2 }
        vm.cache.ensure(0, 3); awaitUntil { vm.cache.get(0) != null }
        val first = vm.cache.get(0)!!
        vm.enterSelection(first.id); vm.deleteSelected()
        awaitUntil(what = "row deleted") { vm.ui.value.selection == null && vm.cache.total.value >= 1 }
        vm.setQuery("zzz-nothing"); awaitUntil { vm.cache.loaded.value && vm.cache.total.value == 0 }
        vm.setQuery(""); awaitUntil { vm.cache.total.value >= 1 }
        vm.clearAll(); awaitUntil { vm.cache.total.value == 0 }
        r.close()
    }

    // ---------------- Settings ----------------
    @Test fun settingsAreOptimisticThenClamped() = runTest {
        val r = Rig(fast(30)).boot(); val vm = SettingsViewModel(r.store, debounceMs = 40)
        vm.set("listen.window_s", 3)                                    // below range
        awaitUntil { vm.settings.value.int("listen.window_s") == 3 }    // shown immediately
        awaitUntil(what = "clamped by the core") { r.store.state.value.settings.int("listen.window_s") == 8 }
        awaitUntil { vm.settings.value.int("listen.window_s") == 8 }
        vm.set("ui.theme", "light"); awaitUntil { r.store.state.value.settings.str("ui.theme") == "light" }
        awaitUntil { vm.ui.value.diag != null }
        r.close()
    }

    private suspend fun <T : Any> awaitValue(f: () -> T?): T { var v: T? = null; awaitUntil { v = f(); v != null }; return v!! }
}
