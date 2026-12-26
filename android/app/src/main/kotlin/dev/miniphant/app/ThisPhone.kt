package dev.miniphant.app

import android.content.Context
import android.os.Build
import android.provider.Settings
import java.util.Base64
import uniffi.mphant_ffi.Device
import uniffi.mphant_ffi.DeviceKind
import uniffi.mphant_ffi.generateDeviceKey

/** What the client core needs of Android and cannot ask for itself. The core looks the class and the method up by these names. */
object Native {
    init {
        System.loadLibrary("mphant_ffi")
    }

    /** Lets the core find the name servers of the phone's network. Before anything else of it. */
    external fun attach(context: Context)
}

/** This phone as its machines know it. */
class ThisPhone(context: Context, mark: String) {
    /** Its end of the way to every machine, with the key they know it by: a phone without that key has to be paired anew. */
    val device: Device

    /** What a machine calls it; one that knows another by that name adds a number. */
    val name: String =
        Settings.Global.getString(context.contentResolver, Settings.Global.DEVICE_NAME)
            ?.filterNot(Char::isISOControl)?.trim()?.trimStart('-')?.take(NAME_LENGTH)?.ifEmpty { null }
            ?: Build.MODEL

    /**
     * What a machine joined over SSH calls it. There a login of the same name
     * takes the place of the one before, and the name of a device that was
     * paired is refused: [mark] makes it this phone's alone.
     */
    val nameOverSsh = "$name $mark"

    val kind: DeviceKind =
        if (context.resources.configuration.smallestScreenWidthDp >= TABLET_DP) DeviceKind.TABLET else DeviceKind.PHONE

    init {
        Native.attach(context)
        val file = SealedFile(context, "device")
        val kept = file.read()?.let(Base64.getDecoder()::decode)
        device = Device(kept ?: generateDeviceKey().also { file.write(Base64.getEncoder().encodeToString(it)) })
    }

    private companion object {
        const val NAME_LENGTH = 60

        /** From here on Android calls a screen a tablet's. */
        const val TABLET_DP = 600
    }
}
