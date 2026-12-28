package dev.miniphant.app

import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier

/**
 * How this app comes by newer versions of itself. Each flavour has a
 * `newVersions` that makes its own: `apk` fetches them, and Google Play brings
 * them to `play`, which has nothing to do for it.
 */
interface NewVersions {
    /** Where the user gets the newest version by hand. */
    val page: String

    fun machinesChanged(machines: List<MachineState>) = Unit

    /** Offers a newer version; null while there is none. */
    @Composable
    fun card(): (@Composable (Modifier) -> Unit)? = null

    /** What Settings › About lets the user choose about it. */
    @Composable
    fun Choices() = Unit
}
