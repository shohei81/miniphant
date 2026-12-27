package dev.miniphant.app

import android.app.Activity
import android.content.Context
import android.content.ContextWrapper
import android.content.res.Configuration
import android.os.LocaleList
import android.view.ContextThemeWrapper

/**
 * [activity] in the language the user chose for the app. The app's view is
 * made with it, as each sheet, dialog and menu has a window of its own, whose
 * language comes from the view it was opened from.
 */
class Speaking(private val activity: Activity) : ContextWrapper(activity) {
    private var tag: String? = null
    private var spoken: Context = activity

    /** Speaks the language [tag] from now on, the system's without one; returns the activity as it speaks it. */
    fun speak(tag: String?): Context {
        if (tag != this.tag) {
            this.tag = tag
            spoken = if (tag == null) {
                activity
            } else {
                ContextThemeWrapper(activity, R.style.Theme_Miniphant).apply {
                    applyOverrideConfiguration(Configuration().apply { setLocales(LocaleList.forLanguageTags(tag)) })
                }
            }
        }
        return spoken
    }

    override fun getResources() = spoken.resources

    override fun getAssets() = spoken.assets

    override fun getTheme() = spoken.theme
}
