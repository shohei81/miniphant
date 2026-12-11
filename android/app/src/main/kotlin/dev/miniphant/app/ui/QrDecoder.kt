package dev.miniphant.app.ui

import com.google.zxing.BinaryBitmap
import com.google.zxing.LuminanceSource
import com.google.zxing.PlanarYUVLuminanceSource
import com.google.zxing.ReaderException
import com.google.zxing.common.HybridBinarizer
import com.google.zxing.qrcode.QRCodeReader

/** Reads the text of a QR code in a grayscale camera frame. */
internal class QrDecoder {
    private val reader = QRCodeReader()

    /**
     * The text of the code in [luminance], a frame [width] by [height] pixels
     * whose rows start [rowStride] bytes apart, or null if it shows none.
     */
    fun decode(luminance: ByteArray, rowStride: Int, width: Int, height: Int): String? {
        // Rows may be padded: the source is told the stride and crops to the width.
        val source = PlanarYUVLuminanceSource(luminance, rowStride, height, 0, 0, width, height, false)
        // The apps draw the code dark on light, but the hub prints it as
        // text: a terminal that ignores the colors, or a copy pasted into a
        // dark one, shows it light-on-dark, which the reader does not look for.
        return read(source) ?: read(source.invert())
    }

    private fun read(source: LuminanceSource): String? =
        try {
            reader.decode(BinaryBitmap(HybridBinarizer(source))).text
        } catch (_: ReaderException) {
            null
        }
}
