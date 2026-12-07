package com.audioid.app.ui.nav

/**
 * Screens. The bottom bar shows three slots (Бібліотека · Слухання · Налаштування); Compile and History are
 * reached from Library and Listen respectively. `app.navigate{home}` maps to Listen (Home is merged into Listen).
 */
enum class Route(val wire: String) {
    Library("library"), Compile("compile"), Listen("listen"), History("history"), Settings("settings");

    companion object {
        fun fromWire(s: String?): Route? = when (s) {
            "home", "listen" -> Listen
            else -> values().firstOrNull { it.wire == s }
        }
    }
}
