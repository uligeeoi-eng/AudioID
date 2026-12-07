package com.audioid.app.ui.nav

/** Immutable navigation state (held in `rememberSaveable` by `AudioIdRoot`); no navigation-compose (D-12). */
data class NavState(val route: Route = Route.Listen, val previousTab: Route = Route.Listen) {

    fun go(to: Route): NavState =
        if (to == route) this else copy(route = to, previousTab = if (route != Route.Settings) route else previousTab)

    /** Where "Назад" leads from the current screen; null = not handled here (let the shell minimise/close the app). */
    fun back(): NavState? = when (route) {
        Route.Settings -> copy(route = previousTab.takeIf { it != Route.Settings } ?: Route.Listen)
        Route.History -> copy(route = Route.Listen)
        Route.Compile -> copy(route = Route.Library)
        Route.Library, Route.Listen -> null
    }

    fun encode(): String = "${route.wire}|${previousTab.wire}"

    companion object {
        fun decode(s: String?): NavState {
            val p = s?.split('|') ?: return NavState()
            val r = Route.fromWire(p.getOrNull(0)) ?: Route.Listen
            val t = Route.fromWire(p.getOrNull(1)) ?: Route.Listen
            return NavState(r, t)
        }
    }
}
