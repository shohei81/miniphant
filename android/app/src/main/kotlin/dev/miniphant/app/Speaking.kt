package dev.miniphant.app

import android.content.Context
import android.content.ContextWrapper
import android.content.res.AssetManager
import android.content.res.Configuration
import android.content.res.Resources
import android.os.LocaleList
import android.view.ContextThemeWrapper
import java.util.Locale

/**
 * [base] in the language the user [chosen] for the app, whatever that is at
 * the moment. The app's view is made with it, as each sheet, dialog and menu
 * has a window of its own, whose language comes from the view it was opened
 * from; and so is what is said without a screen, such as a notification.
 */
class Speaking(private val base: Context, private val chosen: Setting<LanguageChoice>) : ContextWrapper(base) {
    private var tag: String? = null
    private var last: Context = base

    /** The context of the language chosen now. */
    val spoken: Context
        @Synchronized get() {
            val tag = chosen.value.tag
            if (tag != this.tag) {
                this.tag = tag
                last = if (tag == null) {
                    base
                } else {
                    ContextThemeWrapper(base, R.style.Theme_Miniphant).apply {
                        applyOverrideConfiguration(Configuration().apply { setLocales(LocaleList.forLanguageTags(tag)) })
                    }
                }
            }
            return last
        }

    override fun getResources(): Resources = spoken.resources

    override fun getAssets(): AssetManager = spoken.assets

    override fun getTheme(): Resources.Theme = spoken.theme
}

/** The language these are in, for times and dates: English, too, on a phone whose language the app does not have. */
val Resources.language: Locale
    get() = configuration.locales[0].takeIf { it.language == "ja" || it.language == "en" } ?: Locale.ENGLISH
