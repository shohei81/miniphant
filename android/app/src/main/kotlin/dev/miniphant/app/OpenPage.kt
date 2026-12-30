package dev.miniphant.app

import android.annotation.SuppressLint
import android.content.Context
import android.content.MutableContextWrapper
import android.graphics.Bitmap
import android.graphics.Rect
import android.net.Uri
import android.net.http.SslError
import android.os.Handler
import android.os.Looper
import android.view.ContextThemeWrapper
import android.view.PixelCopy
import android.view.View
import android.view.ViewGroup
import android.view.Window
import android.webkit.CookieManager
import android.webkit.HttpAuthHandler
import android.webkit.JsPromptResult
import android.webkit.JsResult
import android.webkit.MimeTypeMap
import android.webkit.RenderProcessGoneDetail
import android.webkit.ServiceWorkerController
import android.webkit.SslErrorHandler
import android.webkit.ValueCallback
import android.webkit.WebChromeClient
import android.webkit.WebResourceError
import android.webkit.WebResourceRequest
import android.webkit.WebResourceResponse
import android.webkit.WebSettings
import android.webkit.WebView
import android.webkit.WebViewClient
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.core.graphics.createBitmap
import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import androidx.webkit.ProxyConfig
import androidx.webkit.ProxyController
import androidx.webkit.ScriptHandler
import androidx.webkit.UserAgentMetadata
import androidx.webkit.WebSettingsCompat
import androidx.webkit.WebViewCompat
import androidx.webkit.WebViewFeature
import java.io.ByteArrayInputStream
import java.io.ByteArrayOutputStream
import kotlin.coroutines.resume
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.conflate
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.filter
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.runningFold
import kotlinx.coroutines.launch
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull
import org.json.JSONTokener
import uniffi.mphant_ffi.HubException
import uniffi.mphant_ffi.PageDoor
import uniffi.mphant_ffi.Session
import uniffi.mphant_ffi.SessionStatus

/** How long a page that is not on show stays as it was left: long enough to choose a file, to answer a message, to write to the agent. */
private const val RESTS_MILLIS = 10 * 60_000L

/** How soon a page of files may load again. */
private const val AGAIN_MILLIS = 1_000L

/** How long the page may take to say what is selected in it. */
private const val SELECTION_MILLIS = 500L

/** From this size on a picture is a JPEG. */
private const val PNG_BYTES = 1_500_000

/** Dialogs that come so soon after the one before, one after another, keep the user from leaving. */
private const val PESTERS_MILLIS = 1_000L
private const val PESTERS = 3

/** How wide a page is as on a computer. */
private const val COMPUTER_WIDTH = 1280

/** What the client core puts into each answer that it makes itself, for a program that gave none. */
private const val OWN_ANSWER = "Proxy-Status"

/** Has a page laid out for a computer, whatever it says of a phone. */
private const val WIDE = """
(() => {
  if (self !== top) return;
  const says = 'width=$COMPUTER_WIDTH', named = 'meta[name="viewport" i]';
  const say = () => { for (const meta of document.querySelectorAll(named)) if (meta.content !== says) meta.content = says; };
  const seen = new MutationObserver(say);
  seen.observe(document, { childList: true, subtree: true });
  document.addEventListener('DOMContentLoaded', () => {
    seen.disconnect();
    if (!document.querySelector(named)) document.head?.append(Object.assign(document.createElement('meta'), { name: 'viewport' }));
    say();
  });
})()
"""

/** What a script of the page asks, until it is answered: with [given] for a text of the user's. */
class PageAsks(val says: String, val given: String?, val choice: Boolean, private val result: JsResult) {
    fun answer(yes: Boolean, text: String = "") {
        when {
            !yes -> result.cancel()
            result is JsPromptResult -> result.confirm(text)
            else -> result.confirm()
        }
    }
}

/** A page asks who the user is, as its server wants it: a name and a password. */
class PageSignIn(private val host: String, private val realm: String?, private val handler: HttpAuthHandler) {
    fun asksLike(other: PageSignIn) = host == other.host && realm == other.realm

    /** Without a [name] it is not said. */
    fun answer(name: String?, password: String = "") = if (name == null) handler.cancel() else handler.proceed(name, password)
}

/** The files a page asks for: of which [types], and whether it takes [several]. */
class PageWants(val types: Array<String>, val several: Boolean)

/**
 * The one page that is open: a web view, and the way from it to the page's
 * machine. It outlives the activity, so that a phone that is unfolded or
 * turned shows what it showed, with what was typed into it. While no page is
 * open there is neither a way nor a web view.
 */
class OpenPage(private val app: MiniphantApp) : ViewModel() {
    enum class State {
        Loading,
        Shown,

        /** Nothing answers there; it is tried again. */
        Silent,

        /** The session has no such file. */
        Missing,

        /** What showed the page ended. */
        Stopped,

        /** The phone's web view cannot be led to a machine. */
        Outdated,
    }

    /** The way to a machine: open as long as [held] is. */
    private class Door(val held: PageDoor, val pass: ProxyPass)

    private val hubs = app.hubs
    private val stores = app.pageStores
    private val proxies get() = ProxyController.getInstance()

    var session by mutableStateOf<SessionKey?>(null)
        private set
    var place by mutableStateOf<PagePlace?>(null)
        private set
    var title by mutableStateOf<String?>(null)
        private set
    var state by mutableStateOf(State.Loading)
        private set

    /** In percent; 100 when nothing is on its way. */
    var progress by mutableIntStateOf(100)
        private set
    var canGoBack by mutableStateOf(false)
        private set
    var canGoForward by mutableStateOf(false)
        private set

    /** It is laid out as on a computer. */
    var computer by mutableStateOf(false)
        private set
    var web by mutableStateOf<WebView?>(null)
        private set
    var asks by mutableStateOf<PageAsks?>(null)
        private set
    var wants by mutableStateOf<PageWants?>(null)
        private set

    /** Parts of a page may ask at the same time. */
    var signIns by mutableStateOf(emptyList<PageSignIn>())
        private set

    /** The package that shows pages on this phone, and its name, for one that is [State.Outdated]. */
    val shower: Pair<String, String>
        get() {
            val found = WebViewCompat.getCurrentWebViewPackage(app)
            val name = found?.applicationInfo?.loadLabel(app.packageManager)?.toString()
            return (found?.packageName ?: "com.google.android.webview") to (name ?: "Android System WebView")
        }

    private val visible = MutableStateFlow(false)
    private var door: Door? = null
    private var context: MutableContextWrapper? = null
    private var wide: ScriptHandler? = null
    private var workers: ServiceWorkerController? = null

    /** The ports the session's files had. */
    private val files = HashSet<Int>()

    /** Becomes true once what is loaded is there, false if it does not come. */
    private var comes: CompletableDeferred<State>? = null
    private var loading: Job? = null
    private var following: Job? = null
    private var resting: Job? = null
    private var picked: ValueCallback<Array<Uri>>? = null
    private var answeredAt = 0L
    private var pesters = 0

    /** Shows [place], which the session [of] led to, in place of what was open. */
    fun open(of: SessionKey, place: PagePlace) {
        if (session != of) {
            close()
            session = of
            following = viewModelScope.launch { follow(of) }
        }
        load(place)
    }

    /** Lets go of the page and of the way to it. */
    fun close() {
        following?.cancel()
        resting?.cancel()
        rest()
        session = null
        place = null
        title = null
        computer = false
        files.clear()
    }

    override fun onCleared() = close()

    /** Somebody sees it, or nobody does any more. */
    fun shown(on: Boolean) {
        visible.value = on
        resting?.cancel()
        if (on) {
            web?.onResume()
            val place = place
            if (web == null && place != null && loading?.isActive != true) load(place)
        } else {
            web?.onPause()
            resting = viewModelScope.launch {
                delay(RESTS_MILLIS)
                rest()
            }
        }
    }

    /** Ends the web view first: without the proxy it would look for the pages on this phone. */
    private fun rest() {
        loading?.cancel()
        drop()
        val was = door ?: return
        door = null
        // They may outlive the page for a while.
        workers?.serviceWorkerWebSettings?.blockNetworkLoads = true
        workers = null
        proxies.clearProxyOverride(Runnable::run) {}
        was.held.destroy()
    }

    private fun drop() {
        val was = web ?: return
        asks?.answer(yes = false)
        asks = null
        signIns.forEach { it.answer(name = null) }
        signIns = emptyList()
        picked(null)
        wants = null
        web = null
        wide = null
        (was.parent as? ViewGroup)?.removeView(was)
        was.destroy()
        state = State.Loading
        progress = 100
        canGoBack = false
        canGoForward = false
    }

    /** Has it in [frame], a view of an activity whose [ground] it takes its language from, light or [dark]. */
    fun showIn(frame: ViewGroup, ground: Context, dark: Boolean) {
        val web = web ?: return
        val theme = if (dark) android.R.style.Theme_Material_NoActionBar else android.R.style.Theme_Material_Light_NoActionBar
        context?.baseContext = ContextThemeWrapper(ground, theme)
        web.settings.textZoom = (ground.resources.configuration.fontScale * 100).toInt()
        if (web.parent === frame) return
        (web.parent as? ViewGroup)?.removeView(web)
        frame.addView(web, ViewGroup.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT))
    }

    /** The activity of [frame] goes: it is not to be kept for the page. */
    fun leave(frame: ViewGroup) {
        val web = web ?: return
        if (web.parent !== frame) return
        frame.removeView(web)
        context?.baseContext = app
    }

    fun reload() {
        val place = place ?: return
        if (state == State.Shown) web?.reload() else load(place)
    }

    /** Whether there was a page to go back to. */
    fun goBack(): Boolean {
        if (state != State.Shown || web?.canGoBack() != true) return false
        web?.goBack()
        return true
    }

    fun goForward() {
        web?.goForward()
    }

    fun showAsOnComputer(on: Boolean) {
        computer = on
        web?.let(::dress)
        // Not a reload, which would keep how near it was.
        place?.let(::load)
    }

    private fun load(place: PagePlace) {
        val of = session ?: return
        if (this.place != place) title = null
        this.place = place
        loading?.cancel()
        state = State.Loading
        loading = viewModelScope.launch {
            if (!canLead()) {
                state = State.Outdated
                return@launch
            }
            var tried = 0
            while (true) {
                visible.first { it }
                hubs.machines.first { all -> all.any { it.id == of.machineId && it.connected && it.showsPages } }
                val came = try {
                    come(of, this@OpenPage.place ?: return@launch)
                } catch (_: HubException.Refused) {
                    State.Silent
                } catch (_: HubException) {
                    // The machine went away meanwhile: it is waited for.
                    State.Loading
                }
                state = came
                if (came == State.Shown || came == State.Missing) return@launch
                delay(retryPause(tried++))
            }
        }
    }

    /** Loads [place] once, and says what came of it. */
    private suspend fun come(of: SessionKey, place: PagePlace): State {
        val door = lead(of.machineId)
        val url = when (place) {
            is PagePlace.Served -> door.held.address(place.url)
            is PagePlace.InFile -> door.held.file(of.sessionId, place.path).also { files += ownPort(it) ?: return State.Silent } + place.rest
        }
        val web = web ?: make(of.machineId).also { web = it }
        workers?.serviceWorkerWebSettings?.blockNetworkLoads = false
        val coming = CompletableDeferred<State>()
        comes = coming
        door.pass.loads()
        web.loadUrl(url)
        val came = coming.await()
        if (came != State.Missing || place !is PagePlace.InFile) return came
        // Agents name a file without its folder.
        val name = "/${place.path.removePrefix("./")}"
        val there = hubs.findFiles(of, place.path).files.filter { it.endsWith(name) }.singleOrNull() ?: return came
        this.place = place.copy(path = there)
        return come(of, place.copy(path = there))
    }

    /** Whether the phone's web view can have a proxy for the machine's addresses alone. */
    private fun canLead(): Boolean =
        WebViewCompat.getCurrentWebViewPackage(app) != null &&
            WebViewFeature.isFeatureSupported(WebViewFeature.PROXY_OVERRIDE) &&
            WebViewFeature.isFeatureSupported(WebViewFeature.PROXY_OVERRIDE_REVERSE_BYPASS)

    /** The way to the machine, the one there is while that leads there. */
    private suspend fun lead(machineId: String): Door {
        val held = hubs.pageDoor(machineId)
        val proxy = held.proxy()
        val now = door
        if (proxy == null || proxy == now?.pass?.proxy) {
            held.destroy()
            // Without a port left on this phone there will be one later.
            return now ?: throw HubException.Closed("")
        }
        var taken = false
        try {
            suspendCancellableCoroutine { applied ->
                val config = ProxyConfig.Builder()
                    .addProxyRule("${ProxyPass.HOST}:${proxy.port}")
                    // First, as later rules count before earlier ones.
                    .removeImplicitRules()
                    .setReverseBypassEnabled(true)
                    // All of the loopback: a page is not to look at what other apps of this phone have there.
                    .apply { for (host in listOf("localhost", "*.localhost", "127.0.0.0/8", "0.0.0.0", "[::1]")) addBypassRule(host) }
                    .build()
                proxies.setProxyOverride(config, Runnable::run) { if (applied.isActive) applied.resume(Unit) }
            }
            val opened = Door(held, ProxyPass(proxy))
            door = opened
            taken = true
            now?.held?.destroy()
            return opened
        } finally {
            if (!taken) held.destroy()
        }
    }

    /** Loads a page of files again when they changed, and once the agent has ended a turn. */
    private suspend fun follow(of: SessionKey) {
        hubs.machines.map { all -> all.find { it.id == of.machineId }?.sessions?.find { it.id == of.sessionId } }
            .distinctUntilChanged()
            .runningFold(Pair<Session?, Session?>(null, null)) { (_, before), now -> before to now }
            .filter { (before, now) ->
                before != null && now != null &&
                    (before.changes != now.changes || (before.status == SessionStatus.WORKING && now.status != SessionStatus.WORKING))
            }
            .conflate()
            .collect {
                visible.first { it }
                if (place is PagePlace.InFile && (state == State.Shown || state == State.Missing)) reload()
                delay(AGAIN_MILLIS)
            }
    }

    @SuppressLint("SetJavaScriptEnabled")
    private suspend fun make(machineId: String): WebView {
        val wrapper = MutableContextWrapper(app)
        context = wrapper
        val web = WebView(wrapper)
        workers = stores.give(web, machineId)
        web.importantForAutofill = View.IMPORTANT_FOR_AUTOFILL_NO_EXCLUDE_DESCENDANTS
        web.webViewClient = Visits()
        web.webChromeClient = Chrome()
        web.settings.apply {
            // It is what pages are made of. Nothing of the app is given to it.
            javaScriptEnabled = true
            domStorageEnabled = true
            allowFileAccess = false
            allowContentAccess = false
            setGeolocationEnabled(false)
            useWideViewPort = true
            loadWithOverviewMode = true
            builtInZoomControls = true
            displayZoomControls = false
        }
        dress(web)
        return web
    }

    /** As on a phone, or as on a computer. */
    private fun dress(web: WebView) {
        val phone = WebSettings.getDefaultUserAgent(app)
        web.settings.userAgentString = if (computer) computerAgent(phone) else phone
        if (WebViewFeature.isFeatureSupported(WebViewFeature.USER_AGENT_METADATA)) {
            val about = UserAgentMetadata.Builder(WebSettingsCompat.getUserAgentMetadata(web.settings)).setMobile(!computer)
            WebSettingsCompat.setUserAgentMetadata(web.settings, about.setPlatform(if (computer) "Linux" else "Android").build())
        }
        if (!WebViewFeature.isFeatureSupported(WebViewFeature.DOCUMENT_START_SCRIPT)) return
        wide?.remove()
        wide = if (computer) WebViewCompat.addDocumentStartJavaScript(web, WIDE, setOf("*")) else null
    }

    /** What the user sees of the page in [window], as an agent's picture, and the ending of its name. */
    suspend fun picture(window: Window): Pair<ByteArray, String>? {
        val web = web?.takeIf { state == State.Shown && it.width > 0 && it.height > 0 } ?: return null
        val (left, top) = IntArray(2).also(web::getLocationInWindow)
        val (width, height) = pictureSize(web.width, web.height, web.resources.displayMetrics.density)
        val bitmap = createBitmap(width, height)
        // What the window shows has videos and canvases in it, too; a view that draws itself leaves them out.
        val copied = suspendCancellableCoroutine { done ->
            val part = Rect(left, top, left + web.width, top + web.height)
            PixelCopy.request(window, part, bitmap, { done.resume(it == PixelCopy.SUCCESS) }, Handler(Looper.getMainLooper()))
        }
        if (!copied) return null
        return withContext(Dispatchers.Default) {
            val out = ByteArrayOutputStream()
            bitmap.compress(Bitmap.CompressFormat.PNG, 100, out)
            if (out.size() <= PNG_BYTES) return@withContext out.toByteArray() to "png"
            out.reset()
            bitmap.compress(Bitmap.CompressFormat.JPEG, 85, out)
            out.toByteArray() to "jpg"
        }
    }

    /** The text that is selected in the page. */
    suspend fun selected(): String {
        val web = web ?: return ""
        val said = withTimeoutOrNull(SELECTION_MILLIS) {
            suspendCancellableCoroutine { done ->
                web.evaluateJavascript("String(getSelection())") { if (done.isActive) done.resume(it) }
            }
        }
        return said?.let { JSONTokener(it).nextValue() as? String }.orEmpty()
    }

    fun answer(yes: Boolean, text: String = "") {
        asks?.answer(yes, text)
        asks = null
        answeredAt = System.currentTimeMillis()
    }

    /** Answers the first of [signIns], and those that ask the same; null for nobody. */
    fun signIn(name: String?, password: String = "") {
        val first = signIns.firstOrNull() ?: return
        val (same, others) = signIns.partition(first::asksLike)
        signIns = others
        same.forEach { it.answer(name, password) }
    }

    /** The system's picker is on its way. */
    fun asked() {
        wants = null
    }

    /** What the user picked for the page; null for nothing. */
    fun picked(files: List<Uri>?) {
        picked?.onReceiveValue(files?.toTypedArray())
        picked = null
    }

    private fun ways() {
        val web = web ?: return
        canGoBack = web.canGoBack()
        canGoForward = web.canGoForward()
    }

    /** What was on its way ended as [state]; a page that led there itself is tried like one that was opened. */
    private fun ended(state: State, url: String) {
        if (comes?.complete(state) == true) return
        if (state != State.Shown) placeOf(url, files)?.let(::load)
    }

    private inner class Visits : WebViewClient() {
        override fun shouldOverrideUrlLoading(view: WebView, request: WebResourceRequest): Boolean {
            val url = request.url.toString()
            return when (leads(url, request.isForMainFrame, request.hasGesture())) {
                Leads.Here -> false
                Leads.Nowhere -> true
                Leads.Browser -> {
                    view.context.browse(url)
                    true
                }
            }
        }

        /** A form that is sent to the web is not asked about above. With no content the page stays. */
        override fun shouldInterceptRequest(view: WebView, request: WebResourceRequest): WebResourceResponse? {
            if (!request.isForMainFrame || leads(request.url.toString(), whole = true, touched = false) == Leads.Here) return null
            return WebResourceResponse("text/plain", "utf-8", 204, "No Content", emptyMap(), ByteArrayInputStream(ByteArray(0)))
        }

        override fun onReceivedHttpAuthRequest(view: WebView, handler: HttpAuthHandler, host: String, realm: String?) {
            val pass = door?.pass
            when {
                pass != null && pass.asks(host, realm) -> handler.proceed(pass.proxy.user, pass.proxy.password)
                // The proxy again: it does not take what it was given, or a page has learned how it asks.
                pass != null && realm == pass.proxy.realm -> handler.cancel()
                else -> signIns += PageSignIn(host, realm, handler)
            }
        }

        /** What a program of the machine has is one it made itself. */
        override fun onReceivedSslError(view: WebView, handler: SslErrorHandler, error: SslError) =
            if (ownPort(error.url) != null) handler.proceed() else handler.cancel()

        override fun onReceivedError(view: WebView, request: WebResourceRequest, error: WebResourceError) {
            if (request.isForMainFrame) ended(State.Silent, request.url.toString())
        }

        override fun onReceivedHttpError(view: WebView, request: WebResourceRequest, response: WebResourceResponse) {
            if (!request.isForMainFrame) return
            if (response.responseHeaders.orEmpty().none { (name, _) -> name.equals(OWN_ANSWER, ignoreCase = true) }) return
            // A file that is not there, or is not for a page; or nobody to ask.
            ended(if (response.statusCode == 502) State.Silent else State.Missing, request.url.toString())
        }

        override fun onPageCommitVisible(view: WebView, url: String) {
            door?.pass?.through()
            ended(State.Shown, url)
        }

        override fun doUpdateVisitedHistory(view: WebView, url: String, isReload: Boolean) {
            // Where a page that does not answer would be is known already.
            if (state == State.Shown || comes?.isCompleted == false) placeOf(url, files)?.let { place = it }
            ways()
        }

        override fun onPageFinished(view: WebView, url: String) {
            progress = 100
            ways()
        }

        override fun onRenderProcessGone(view: WebView, detail: RenderProcessGoneDetail): Boolean {
            loading?.cancel()
            drop()
            // Android takes the memory of one that nobody sees; it comes back with whoever does.
            if (detail.didCrash() || visible.value) state = State.Stopped
            return true
        }
    }

    private inner class Chrome : WebChromeClient() {
        override fun onProgressChanged(view: WebView, now: Int) {
            progress = now
        }

        override fun onReceivedTitle(view: WebView, said: String?) {
            // What the web view shows for one that does not answer has a title, too.
            if (state != State.Shown && comes?.isCompleted != false) return
            // Without a title it is called by its address.
            title = said?.takeUnless { it.isBlank() || it == view.url || it == view.url?.substringAfter("://") }
        }

        override fun onJsAlert(view: WebView, url: String, message: String, result: JsResult) = ask(PageAsks(message, null, choice = false, result))

        override fun onJsConfirm(view: WebView, url: String, message: String, result: JsResult) = ask(PageAsks(message, null, choice = true, result))

        override fun onJsPrompt(view: WebView, url: String, message: String, given: String?, result: JsPromptResult) =
            ask(PageAsks(message, given.orEmpty(), choice = true, result))

        /** The user has said where to go. */
        override fun onJsBeforeUnload(view: WebView, url: String, message: String, result: JsResult): Boolean {
            result.confirm()
            return true
        }

        private fun ask(one: PageAsks): Boolean {
            pesters = if (System.currentTimeMillis() - answeredAt < PESTERS_MILLIS) pesters + 1 else 0
            asks?.answer(yes = false)
            asks = one.takeIf { pesters < PESTERS }
            if (asks == null) one.answer(yes = false)
            return true
        }

        override fun onShowFileChooser(view: WebView, callback: ValueCallback<Array<Uri>>, params: FileChooserParams): Boolean {
            picked(null)
            picked = callback
            wants = PageWants(typesOf(params.acceptTypes), params.mode == FileChooserParams.MODE_OPEN_MULTIPLE)
            return true
        }
    }

    private companion object {
        /** The types a file field takes, which may be written as endings: `.pdf`. */
        fun typesOf(accepts: Array<String>): Array<String> {
            val types = accepts.flatMap { it.split(',') }.map(String::trim).mapNotNull {
                if (it.startsWith('.')) MimeTypeMap.getSingleton().getMimeTypeFromExtension(it.drop(1).lowercase()) else it.ifEmpty { null }
            }
            return types.distinct().toTypedArray().ifEmpty { arrayOf("*/*") }
        }
    }
}
