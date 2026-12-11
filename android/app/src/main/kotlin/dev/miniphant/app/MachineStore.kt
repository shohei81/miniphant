package dev.miniphant.app

import android.content.Context
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.AtomicFile
import java.io.File
import java.io.FileNotFoundException
import java.io.IOException
import java.security.KeyStore
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec
import org.json.JSONArray
import org.json.JSONObject

/** A paired machine as kept on disk. Not a data class: `toString` must not print the link. */
class SavedMachine(
    val id: String,
    val link: String,
    val localName: String?,
    val hubName: String?,
    /** The relay chosen for the machine on this phone, used over the one its hub names. */
    val relay: String? = null,
)

/**
 * The paired machines on disk. A pairing link gives shell-equivalent access
 * to its machine, so the file is sealed with an AES-GCM key that never leaves
 * the Android Keystore and is kept where backups do not reach.
 */
class MachineStore(context: Context) {
    private val file = AtomicFile(File(context.noBackupFilesDir, "machines"))

    fun load(): List<SavedMachine> {
        val sealed = try {
            file.readFully()
        } catch (_: FileNotFoundException) {
            return emptyList()
        }
        val cipher = Cipher.getInstance(TRANSFORMATION)
        cipher.init(Cipher.DECRYPT_MODE, key(), GCMParameterSpec(TAG_BITS, sealed, 0, IV_BYTES))
        val plain = cipher.doFinal(sealed, IV_BYTES, sealed.size - IV_BYTES)
        val machines = JSONArray(String(plain, Charsets.UTF_8))
        return List(machines.length()) { index ->
            val machine = machines.getJSONObject(index)
            SavedMachine(
                id = machine.getString(ID),
                link = machine.getString(LINK),
                localName = machine.stringOrNull(LOCAL_NAME),
                hubName = machine.stringOrNull(HUB_NAME),
                relay = machine.stringOrNull(RELAY),
            )
        }
    }

    fun save(machines: List<SavedMachine>) {
        val json = JSONArray()
        for (machine in machines) {
            json.put(
                JSONObject()
                    .put(ID, machine.id)
                    .put(LINK, machine.link)
                    .putOpt(LOCAL_NAME, machine.localName)
                    .putOpt(HUB_NAME, machine.hubName)
                    .putOpt(RELAY, machine.relay),
            )
        }
        // The Keystore picks a fresh random IV for every encryption.
        val cipher = Cipher.getInstance(TRANSFORMATION)
        cipher.init(Cipher.ENCRYPT_MODE, key())
        val sealed = cipher.doFinal(json.toString().toByteArray(Charsets.UTF_8))
        val out = file.startWrite()
        try {
            out.write(cipher.iv)
            out.write(sealed)
            file.finishWrite(out)
        } catch (e: IOException) {
            file.failWrite(out)
            throw e
        }
    }

    private fun key(): SecretKey {
        val keystore = KeyStore.getInstance(KEYSTORE).apply { load(null) }
        (keystore.getKey(KEY_ALIAS, null) as SecretKey?)?.let { return it }
        val generator = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, KEYSTORE)
        generator.init(
            KeyGenParameterSpec.Builder(
                KEY_ALIAS,
                KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT,
            )
                .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                .setKeySize(256)
                .build(),
        )
        return generator.generateKey()
    }

    private fun JSONObject.stringOrNull(name: String): String? =
        if (isNull(name)) null else getString(name)

    private companion object {
        const val KEYSTORE = "AndroidKeyStore"
        const val KEY_ALIAS = "machines"
        const val TRANSFORMATION = "AES/GCM/NoPadding"
        const val IV_BYTES = 12
        const val TAG_BITS = 128

        const val ID = "id"
        const val LINK = "link"
        const val LOCAL_NAME = "name"
        const val HUB_NAME = "hubName"
        const val RELAY = "relay"
    }
}
