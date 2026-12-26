package dev.miniphant.app

import android.content.res.Resources
import uniffi.mphant_ffi.UsageWindow

/** A window's name: `5 h`, `Week`, or with the models it alone counts, `Opus, Week`. */
fun UsageWindow.name(resources: Resources): String {
    val minutes = minutes.toInt()
    val length = when {
        minutes == 7 * 24 * 60 -> resources.getString(R.string.usage_week)
        minutes == 24 * 60 -> resources.getString(R.string.usage_day)
        minutes % 60 == 0 -> resources.getString(R.string.usage_hours, minutes / 60)
        else -> resources.getString(R.string.usage_minutes, minutes)
    }
    return models?.let { resources.getString(R.string.usage_models, it, length) } ?: length
}
