package dev.miniphant.app.ui

import com.google.zxing.BarcodeFormat
import com.google.zxing.EncodeHintType
import com.google.zxing.qrcode.QRCodeWriter
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class QrDecoderTest {
    private val link = "mphant://pair/" + "BAz9_x-K7mQe2Rt".repeat(10)

    /** A camera frame of [size] pixels a side with padded rows, showing the code for [text]. */
    private fun frame(text: String, size: Int, stride: Int, inverted: Boolean = false): ByteArray {
        val matrix = QRCodeWriter().encode(text, BarcodeFormat.QR_CODE, size, size, mapOf(EncodeHintType.MARGIN to 4))
        val (dark, light) = if (inverted) 0xF0.toByte() to 0x10.toByte() else 0x10.toByte() to 0xF0.toByte()
        // Padding the decoder must skip, as bright as it can be.
        val pixels = ByteArray(stride * size) { 0xFF.toByte() }
        for (y in 0 until size) {
            for (x in 0 until size) pixels[y * stride + x] = if (matrix[x, y]) dark else light
        }
        return pixels
    }

    @Test
    fun readsThePairingLinkFromAFrameWithPaddedRows() {
        assertEquals(link, QrDecoder().decode(frame(link, 480, 512), 512, 480, 480))
    }

    @Test
    fun readsACodeShownLightOnDark() {
        assertEquals(link, QrDecoder().decode(frame(link, 480, 480, inverted = true), 480, 480, 480))
    }

    @Test
    fun ofTwoCodesItReadsTheOneOfMiniphant() {
        val page = "https://shohei81.github.io/miniphant/#download"
        val (ours, other) = frame(link, 480, 480) to frame(page, 480, 480)
        for ((left, right) in listOf(ours to other, other to ours)) {
            val both = ByteArray(960 * 480) { (if (it % 960 < 480) left else right)[it / 960 * 480 + it % 480] }
            assertEquals(link, QrDecoder().decode(both, 960, 960, 480))
        }
    }

    @Test
    fun aFrameWithoutACodeReadsAsNothing() {
        assertNull(QrDecoder().decode(ByteArray(480 * 480) { 0x80.toByte() }, 480, 480, 480))
    }
}
