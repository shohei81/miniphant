package dev.miniphant.app

import android.content.Context
import android.os.Build
import java.security.MessageDigest
import java.util.Base64
import java.util.UUID
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import org.json.JSONArray
import org.json.JSONObject
import uniffi.mphant_ffi.SshAuth
import uniffi.mphant_ffi.SshKeyException
import uniffi.mphant_ffi.SshTarget
import uniffi.mphant_ffi.generateSshKey
import uniffi.mphant_ffi.sshPublicKey

/** A key this phone signs in with. Not a data class: `toString` must not print the private half. */
class SshKey(
    val id: String,
    val name: String,
    val private: String,
    /** What unlocks an imported key that is locked. */
    val passphrase: String?,
    /** The line for `authorized_keys`. */
    val public: String,
    /** It was made on this phone, rather than imported. */
    val own: Boolean,
) {
    /** Which of the keys made on this phone it is. */
    val number: Int get() = name.substringAfterLast(' ').toIntOrNull() ?: 1

    /** `SHA256:…`, as `ssh-keygen -l` shows it. */
    val fingerprint: String get() = fingerprintOf(public)
}

/** The name of the key made here as the [number]th, which are all called [name]. */
fun numbered(name: String, number: Int): String = if (number == 1) name else "$name $number"

/** The fingerprint of a public key given as its line; empty for what is no such line. */
fun fingerprintOf(line: String): String {
    val blob = line.split(' ').getOrNull(1) ?: return ""
    val bytes = try {
        Base64.getDecoder().decode(blob)
    } catch (_: IllegalArgumentException) {
        return ""
    }
    val digest = MessageDigest.getInstance("SHA-256").digest(bytes)
    return "SHA256:" + Base64.getEncoder().withoutPadding().encodeToString(digest)
}

/** A fingerprint short enough for a row: `SHA256:q3Xh…9vKo`. */
fun shortFingerprint(fingerprint: String): String =
    if (fingerprint.length < 20) fingerprint else fingerprint.take(11) + "…" + fingerprint.takeLast(4)

/** The keys this phone signs in with over SSH, and the servers it knows. */
class SshKeys(context: Context) {
    private val file = SealedFile(context, "ssh")
    private val kept = MutableStateFlow(emptyList<SshKey>())

    /** The host key each server showed when the user trusted it, by `host:port`. */
    private val hosts = HashMap<String, String>()

    val keys: StateFlow<List<SshKey>> = kept.asStateFlow()

    init {
        file.read()?.let { saved ->
            val json = JSONObject(saved)
            val list = json.getJSONArray(KEYS)
            kept.value = List(list.length()) {
                val key = list.getJSONObject(it)
                SshKey(key.getString(ID), key.getString(NAME), key.getString(PRIVATE), key.stringOrNull(PASSPHRASE), key.getString(PUBLIC), key.getBoolean(OWN))
            }
            val known = json.getJSONObject(HOSTS)
            for (host in known.keys()) hosts[host] = known.getString(host)
        }
    }

    fun find(id: String): SshKey? = kept.value.find { it.id == id }

    /** This phone's own key, made as [name] when it is first asked for. */
    @Synchronized
    fun own(name: String): SshKey = kept.value.find { it.own } ?: make(name)

    /** Makes another key on this phone; its line names the phone. */
    @Synchronized
    fun make(name: String): SshKey {
        val private = generateSshKey(Build.MODEL)
        val taken = kept.value.filter { it.own }.map { it.number }
        val number = generateSequence(1) { it + 1 }.first { it !in taken }
        return keep(SshKey(UUID.randomUUID().toString(), numbered(name, number), private, null, sshPublicKey(private), own = true))
    }

    /** Keeps a key made elsewhere. Unlocking one takes a moment: call it off the main thread. */
    @Throws(SshKeyException::class)
    fun import(name: String, private: String, passphrase: String?): SshKey {
        // Tried now, so that a wrong passphrase is said where it was typed.
        (if (passphrase == null) SshAuth.key(private) else SshAuth.lockedKey(private, passphrase)).destroy()
        val public = sshPublicKey(private)
        synchronized(this) {
            // The same key again is the one that is there.
            kept.value.find { it.public == public }?.let { return it }
            return keep(SshKey(UUID.randomUUID().toString(), name, private, passphrase, public, own = false))
        }
    }

    private fun keep(key: SshKey): SshKey {
        kept.value += key
        save()
        return key
    }

    /** What [signIn] signs in with; null when its key is not on this phone any more. May take a moment. */
    fun auth(signIn: SshSignIn): SshAuth? {
        if (signIn.key == null) return SshAuth.password(signIn.password.orEmpty())
        val key = find(signIn.key) ?: return null
        return try {
            if (key.passphrase == null) SshAuth.key(key.private) else SshAuth.lockedKey(key.private, key.passphrase)
        } catch (_: SshKeyException) {
            null
        }
    }

    fun target(signIn: SshSignIn): SshTarget =
        SshTarget(signIn.host, signIn.port.toUShort(), signIn.user, trusted(signIn.host, signIn.port))

    @Synchronized
    fun remove(id: String) {
        kept.value = kept.value.filterNot { it.id == id }
        save()
    }

    @Synchronized
    fun trusted(host: String, port: Int): String? = hosts["$host:$port"]

    @Synchronized
    fun trust(host: String, port: Int, hostKey: String) {
        hosts["$host:$port"] = hostKey
        save()
    }

    @Synchronized
    fun forget(host: String, port: Int) {
        if (hosts.remove("$host:$port") != null) save()
    }

    private fun save() {
        val list = JSONArray()
        for (key in kept.value) {
            list.put(JSONObject().put(ID, key.id).put(NAME, key.name).put(PRIVATE, key.private).putOpt(PASSPHRASE, key.passphrase).put(PUBLIC, key.public).put(OWN, key.own))
        }
        file.write(JSONObject().put(KEYS, list).put(HOSTS, JSONObject(hosts.toMap())).toString())
    }

    private companion object {
        const val KEYS = "keys"
        const val HOSTS = "hosts"
        const val ID = "id"
        const val NAME = "name"
        const val PRIVATE = "private"
        const val PUBLIC = "public"
        const val PASSPHRASE = "passphrase"
        const val OWN = "own"
    }
}
