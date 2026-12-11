package dev.miniphant.app

import android.content.Context
import android.content.Intent
import androidx.core.net.toUri
import java.io.IOException
import java.net.InetAddress
import java.net.ServerSocket
import java.net.SocketTimeoutException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.mphant_ffi.HubException

/** A connector being signed in to on one machine. */
data class SignInKey(val machineId: String, val connector: String)

/** Where a sign-in stands. One runs at a time. */
sealed interface SignInState {
    val key: SignInKey
    val title: String

    /** Asking the machine where to sign in. */
    data class Starting(override val key: SignInKey, override val title: String) : SignInState

    /**
     * The browser is open at [url]. With a [code], the page asks for it.
     * Otherwise the service sends the browser back to [redirect] on the
     * machine: this phone [listens] there and hands the address on, or the
     * user pastes the address the browser ended on. [problem] says why the
     * last address handed on did not work.
     */
    data class Waiting(
        override val key: SignInKey,
        override val title: String,
        val url: String,
        val code: String?,
        val redirect: String?,
        val listens: Boolean,
        val problem: String? = null,
    ) : SignInState

    data class Done(override val key: SignInKey, override val title: String) : SignInState

    data class Failed(override val key: SignInKey, override val title: String, val problem: String) : SignInState
}

/**
 * Signs in to connectors that use a browser. The machine is the OAuth
 * client and its redirect address is a loopback one on that machine, which
 * a phone's browser cannot reach. So while the browser is open, this phone
 * answers on the same loopback port itself and hands the address the
 * browser came back to on to the machine, which checks it; where the port
 * cannot be had, the user pastes that address. Lives as long as the
 * process, since the browser is in front meanwhile.
 */
class SignIns(private val context: Context, private val hubs: HubRepository, private val scope: CoroutineScope) {
    private val state = MutableStateFlow<SignInState?>(null)
    private var job: Job? = null
    private var listener: ServerSocket? = null

    val current: StateFlow<SignInState?> = state.asStateFlow()

    fun start(key: SignInKey, title: String) {
        cancel()
        state.value = SignInState.Starting(key, title)
        job = scope.launch {
            try {
                val signIn = hubs.signIn(key.machineId, key.connector)
                val redirect = signIn.redirect?.takeIf { signIn.code == null }
                val listens = redirect != null && listen(key, redirect)
                state.value = SignInState.Waiting(key, title, signIn.url, signIn.code, redirect, listens)
                openBrowser(signIn.url)
                hubs.awaitSignIn(key.machineId, key.connector)
                state.value = SignInState.Done(key, title)
            } catch (e: HubException) {
                state.value = SignInState.Failed(key, title, e.message.orEmpty())
            } finally {
                stopListening()
            }
        }
    }

    /** Opens the sign-in page again, e.g. after the browser was closed. */
    fun reopen() {
        (state.value as? SignInState.Waiting)?.let { openBrowser(it.url) }
    }

    /** Hands the machine the address the user pasted from the browser. */
    fun paste(address: String) {
        val waiting = state.value as? SignInState.Waiting ?: return
        scope.launch { handBack(waiting.key, address.trim()) }
    }

    fun cancel() {
        job?.cancel()
        job = null
        stopListening()
        state.value = null
    }

    /** The outcome was seen. */
    fun dismiss() {
        if (state.value is SignInState.Done || state.value is SignInState.Failed) state.value = null
    }

    private suspend fun handBack(key: SignInKey, address: String) {
        try {
            hubs.finishSignIn(key.machineId, key.connector, address)
        } catch (e: HubException) {
            // The browser may come back again, or the user paste another address.
            val waiting = state.value as? SignInState.Waiting ?: return
            if (waiting.key == key) state.value = waiting.copy(problem = e.message)
        }
    }

    private fun openBrowser(url: String) {
        val view = Intent(Intent.ACTION_VIEW, url.toUri()).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        context.startActivity(view)
    }

    /**
     * Answers on [redirect]'s port of this phone's loopback, where the
     * browser is sent back. False when it cannot: the user pastes instead.
     */
    private fun listen(key: SignInKey, redirect: String): Boolean {
        val uri = redirect.toUri()
        val loopback = uri.scheme == "http" && (uri.host == "127.0.0.1" || uri.host == "localhost")
        if (!loopback || uri.port <= 0) return false
        val socket = try {
            ServerSocket(uri.port, BACKLOG, InetAddress.getByName("127.0.0.1")).apply { soTimeout = ACCEPT_MILLIS }
        } catch (_: IOException) {
            return false
        }
        listener = socket
        val path = uri.path.orEmpty().ifEmpty { "/" }
        scope.launch(Dispatchers.IO) {
            while (isActive && !socket.isClosed) {
                val target = try {
                    socket.accept().use { client ->
                        client.soTimeout = READ_MILLIS
                        val request = client.getInputStream().bufferedReader().readLine().orEmpty()
                        // `GET /callback?code=…&state=… HTTP/1.1`
                        val asked = request.split(' ').getOrNull(1).orEmpty()
                        val ours = asked.substringBefore('?') == path
                        val page = context.getString(if (ours) R.string.sign_in_page_done else R.string.sign_in_page_other)
                        val body = "<!doctype html><meta charset=utf-8><meta name=viewport content=\"width=device-width\"><p>$page</p>"
                            .toByteArray()
                        client.getOutputStream().write(
                            ("HTTP/1.1 ${if (ours) "200 OK" else "404 Not Found"}\r\n" +
                                "Content-Type: text/html; charset=utf-8\r\nContent-Length: ${body.size}\r\n" +
                                "Cache-Control: no-store\r\nConnection: close\r\n\r\n").toByteArray() + body,
                        )
                        asked.takeIf { ours }
                    }
                } catch (_: SocketTimeoutException) {
                    null
                } catch (_: IOException) {
                    if (socket.isClosed) break else null
                } ?: continue
                withContext(Dispatchers.Default) {
                    handBack(key, "http://${uri.host}:${uri.port}$target")
                }
            }
        }
        return true
    }

    private fun stopListening() {
        listener?.close()
        listener = null
    }

    private companion object {
        const val BACKLOG = 4
        const val ACCEPT_MILLIS = 1000
        const val READ_MILLIS = 5000
    }
}
