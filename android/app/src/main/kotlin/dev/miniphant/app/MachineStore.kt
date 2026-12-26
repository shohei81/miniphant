package dev.miniphant.app

import android.content.Context
import org.json.JSONArray
import org.json.JSONObject

/** How a machine is signed in to over SSH. Not a data class: `toString` must not print the password. */
class SshSignIn(
    val host: String,
    val port: Int,
    val user: String,
    /** The key of [SshKeys] it signs in with; null for [password]. */
    val key: String?,
    val password: String?,
) {
    val address: String get() = "$user@" + if (port == SSH_PORT) host else "$host:$port"
}

const val SSH_PORT = 22

/** A machine as kept on disk. Not a data class: `toString` must not print the login. */
class SavedMachine(
    val id: String,
    /** What this phone gets in with. */
    val login: String,
    val localName: String?,
    val hubName: String?,
    /** Set for a machine reached through SSH. */
    val ssh: SshSignIn? = null,
    /** Whether the user leaves the machine in; one left out is not connected to. */
    val on: Boolean = true,
    /** When its connection was lost, in milliseconds since the Unix epoch. */
    val awaySince: Long? = null,
)

/** The machines on disk. A login gives shell-equivalent access to its machine, and so does what signs in over SSH. */
class MachineStore(context: Context) {
    private val file = SealedFile(context, "machines")

    fun load(): List<SavedMachine> {
        val machines = JSONArray(file.read() ?: return emptyList())
        return List(machines.length()) { index ->
            val machine = machines.getJSONObject(index)
            SavedMachine(
                id = machine.getString(ID),
                login = machine.getString(LOGIN),
                localName = machine.stringOrNull(LOCAL_NAME),
                hubName = machine.stringOrNull(HUB_NAME),
                ssh = machine.optJSONObject(SSH)?.let {
                    SshSignIn(it.getString(HOST), it.getInt(PORT), it.getString(USER), it.stringOrNull(KEY), it.stringOrNull(PASSWORD))
                },
                on = !machine.optBoolean(OFF),
                awaySince = machine.optLong(AWAY).takeIf { it > 0 },
            )
        }
    }

    fun save(machines: List<SavedMachine>) {
        val json = JSONArray()
        for (machine in machines) {
            json.put(
                JSONObject()
                    .put(ID, machine.id)
                    .put(LOGIN, machine.login)
                    .putOpt(LOCAL_NAME, machine.localName)
                    .putOpt(HUB_NAME, machine.hubName)
                    .putOpt(
                        SSH,
                        machine.ssh?.let {
                            JSONObject()
                                .put(HOST, it.host)
                                .put(PORT, it.port)
                                .put(USER, it.user)
                                .putOpt(KEY, it.key)
                                .putOpt(PASSWORD, it.password)
                        },
                    )
                    .put(OFF, !machine.on)
                    .putOpt(AWAY, machine.awaySince),
            )
        }
        file.write(json.toString())
    }

    private companion object {
        const val ID = "id"

        /** Named so since it was a link. One kept from then says that its machine has to be paired again. */
        const val LOGIN = "link"
        const val LOCAL_NAME = "name"
        const val HUB_NAME = "hubName"
        const val SSH = "ssh"
        const val HOST = "host"
        const val PORT = "port"
        const val USER = "user"
        const val KEY = "key"
        const val PASSWORD = "password"
        const val OFF = "off"
        const val AWAY = "awaySince"
    }
}

internal fun JSONObject.stringOrNull(name: String): String? = if (isNull(name)) null else getString(name)
