package dev.miniphant.app

import android.content.Context
import android.webkit.CookieManager
import android.webkit.ServiceWorkerController
import android.webkit.WebStorage
import android.webkit.WebView
import androidx.annotation.MainThread
import androidx.webkit.Profile
import androidx.webkit.ProfileStore
import androidx.webkit.WebStorageCompat
import androidx.webkit.WebViewCompat
import androidx.webkit.WebViewFeature
import kotlin.coroutines.resume
import kotlinx.coroutines.suspendCancellableCoroutine

/** Takes service workers from a page: they would stay, and answer for the next machine at the same address. */
private const val NO_WORKERS = "delete Navigator.prototype.serviceWorker"

/**
 * What the pages of each machine keep on this phone: cookies, storage, service
 * workers. All pages are at `localhost`, so that one machine's would count for
 * another's. Each has a profile of the web view; one that has no profiles
 * keeps something for one machine at a time. It goes with its machine.
 */
@MainThread
class PageStores(private val context: Context) {
    /** The machines something may be kept for. */
    private val kept = context.getSharedPreferences("pages", Context.MODE_PRIVATE).names("machines")

    /** Those whose profile is in use since the app started: it can be emptied, but deleted only once the app starts anew. */
    private val used = HashSet<String>()

    /** Has [web], of which nothing was asked yet, keep what is [machineId]'s, and returns what its service workers answer to. */
    suspend fun give(web: WebView, machineId: String): ServiceWorkerController {
        val workers = if (WebViewFeature.isFeatureSupported(WebViewFeature.MULTI_PROFILE)) {
            WebViewCompat.setProfile(web, machineId)
            used += machineId
            kept.value += machineId
            WebViewCompat.getProfile(web).serviceWorkerController
        } else {
            if (kept.value != setOf(machineId)) {
                kept.value += machineId
                empty(WebStorage.getInstance(), CookieManager.getInstance())
                web.clearCache(true)
                kept.value = setOf(machineId)
            }
            if (WebViewFeature.isFeatureSupported(WebViewFeature.DOCUMENT_START_SCRIPT)) {
                WebViewCompat.addDocumentStartJavaScript(web, NO_WORKERS, setOf("*"))
            }
            ServiceWorkerController.getInstance()
        }
        workers.serviceWorkerWebSettings.apply {
            allowFileAccess = false
            allowContentAccess = false
        }
        return workers
    }

    /** Lets go of what was kept for any but these [machines]. */
    suspend fun keepOnly(machines: Set<String>) {
        val gone = kept.value - machines
        if (gone.isEmpty() || WebViewCompat.getCurrentWebViewPackage(context) == null) return
        if (!WebViewFeature.isFeatureSupported(WebViewFeature.MULTI_PROFILE)) {
            empty(WebStorage.getInstance(), CookieManager.getInstance())
            kept.value -= gone
            return
        }
        val profiles = ProfileStore.getInstance()
        for (one in gone) {
            if (one in used) {
                profiles.getProfile(one)?.let { empty(it) }
            } else {
                profiles.deleteProfile(one)
                kept.value -= one
            }
        }
    }

    private suspend fun empty(profile: Profile) = empty(profile.webStorage, profile.cookieManager)

    private suspend fun empty(storage: WebStorage, cookies: CookieManager) = suspendCancellableCoroutine { done ->
        fun emptied() {
            if (done.isActive) done.resume(Unit)
        }
        if (WebViewFeature.isFeatureSupported(WebViewFeature.DELETE_BROWSING_DATA)) {
            WebStorageCompat.deleteBrowsingData(storage, ::emptied)
        } else {
            storage.deleteAllData()
            cookies.removeAllCookies { emptied() }
        }
    }
}
