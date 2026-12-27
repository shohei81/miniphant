package dev.miniphant.app

import android.content.SharedPreferences
import java.lang.reflect.Proxy

/** Preferences that last as long as the test. */
fun preferences(): SharedPreferences {
    val kept = HashMap<Any, Any?>()
    val both = arrayOf(SharedPreferences::class.java, SharedPreferences.Editor::class.java)
    return Proxy.newProxyInstance(SharedPreferences::class.java.classLoader, both) { self, method, args ->
        when (method.name.take(3)) {
            "get" -> kept[args[0]] ?: args[1]
            "put" -> self.also { kept[args[0]] = args[1] }
            "rem" -> self.also { kept -= args[0] }
            "edi" -> self
            else -> null
        }
    } as SharedPreferences
}
