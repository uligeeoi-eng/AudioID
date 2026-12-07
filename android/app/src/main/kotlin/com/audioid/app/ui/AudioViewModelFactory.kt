package com.audioid.app.ui

import androidx.lifecycle.ViewModel
import androidx.lifecycle.ViewModelProvider
import com.audioid.app.ui.screens.compile.CompileViewModel
import com.audioid.app.ui.screens.history.HistoryViewModel
import com.audioid.app.ui.screens.library.LibraryViewModel
import com.audioid.app.ui.screens.listen.ListenViewModel
import com.audioid.app.ui.screens.settings.SettingsViewModel
import com.audioid.app.ui.store.AppStore

/** The only place that wires ViewModels to the app-scope [AppStore] (no DI framework, D-12). */
class AudioViewModelFactory(private val store: AppStore) : ViewModelProvider.Factory {
    @Suppress("UNCHECKED_CAST")
    override fun <T : ViewModel> create(modelClass: Class<T>): T = when (modelClass) {
        LibraryViewModel::class.java -> LibraryViewModel(store)
        CompileViewModel::class.java -> CompileViewModel(store)
        ListenViewModel::class.java -> ListenViewModel(store)
        HistoryViewModel::class.java -> HistoryViewModel(store)
        SettingsViewModel::class.java -> SettingsViewModel(store)
        else -> throw IllegalArgumentException("Unknown ViewModel: ${modelClass.name}")
    } as T
}
