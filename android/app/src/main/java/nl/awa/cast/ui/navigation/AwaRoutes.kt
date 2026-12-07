package nl.awa.cast.ui.navigation

import kotlinx.serialization.Serializable
import top.yukonga.miuix.kmp.nav.core.NavKey

@Serializable
sealed interface AwaRoute : NavKey {
    @Serializable
    data object Camera : AwaRoute

    @Serializable
    data object Settings : AwaRoute

    @Serializable
    data object Appearance : AwaRoute

    @Serializable
    data object ApiHelp : AwaRoute
}
