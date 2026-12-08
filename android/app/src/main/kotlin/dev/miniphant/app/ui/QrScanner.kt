package dev.miniphant.app.ui

import android.util.Size
import androidx.camera.core.CameraSelector
import androidx.camera.core.ImageAnalysis
import androidx.camera.core.ImageProxy
import androidx.camera.core.Preview
import androidx.camera.core.resolutionselector.ResolutionSelector
import androidx.camera.core.resolutionselector.ResolutionStrategy
import androidx.camera.lifecycle.ProcessCameraProvider
import androidx.camera.lifecycle.awaitInstance
import androidx.camera.view.PreviewView
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.viewinterop.AndroidView
import androidx.core.content.ContextCompat
import androidx.lifecycle.compose.LocalLifecycleOwner
import com.google.zxing.BinaryBitmap
import com.google.zxing.LuminanceSource
import com.google.zxing.PlanarYUVLuminanceSource
import com.google.zxing.ReaderException
import com.google.zxing.common.HybridBinarizer
import com.google.zxing.qrcode.QRCodeReader
import java.util.concurrent.Executors
import kotlinx.coroutines.awaitCancellation

/** A pairing code holds about 160 characters; VGA frames leave too few pixels per module. */
private val analysisSize = Size(1280, 720)

/** A live camera preview that reports the text of every QR code it sees, on the main thread. */
@Composable
fun QrScanner(onCode: (String) -> Unit, modifier: Modifier = Modifier) {
    val context = LocalContext.current
    val lifecycleOwner = LocalLifecycleOwner.current
    val previewView = remember { PreviewView(context) }
    val currentOnCode by rememberUpdatedState(onCode)

    LaunchedEffect(lifecycleOwner) {
        val provider = ProcessCameraProvider.awaitInstance(context)
        val preview = Preview.Builder().build().also { it.surfaceProvider = previewView.surfaceProvider }
        val analysis = ImageAnalysis.Builder()
            .setResolutionSelector(
                ResolutionSelector.Builder()
                    .setResolutionStrategy(
                        ResolutionStrategy(analysisSize, ResolutionStrategy.FALLBACK_RULE_CLOSEST_HIGHER_THEN_LOWER),
                    )
                    .build(),
            )
            .setBackpressureStrategy(ImageAnalysis.STRATEGY_KEEP_ONLY_LATEST)
            .build()
        val decoder = QrDecoder()
        val worker = Executors.newSingleThreadExecutor()
        val main = ContextCompat.getMainExecutor(context)
        analysis.setAnalyzer(worker) { image ->
            val text = image.use(decoder::decode)
            if (text != null) main.execute { currentOnCode(text) }
        }
        // Some tablets and laptops only have a camera facing the user.
        val camera =
            if (provider.hasCamera(CameraSelector.DEFAULT_BACK_CAMERA)) {
                CameraSelector.DEFAULT_BACK_CAMERA
            } else {
                CameraSelector.DEFAULT_FRONT_CAMERA
            }
        try {
            provider.bindToLifecycle(lifecycleOwner, camera, preview, analysis)
            awaitCancellation()
        } finally {
            provider.unbindAll()
            worker.shutdown()
        }
    }
    AndroidView(factory = { previewView }, modifier = modifier)
}

private class QrDecoder {
    private val reader = QRCodeReader()
    private var luminance = ByteArray(0)

    fun decode(image: ImageProxy): String? {
        // The first plane of a YUV frame is its grayscale image.
        val plane = image.planes[0]
        val pixels = plane.buffer
        val length = pixels.remaining()
        if (luminance.size < length) luminance = ByteArray(length)
        pixels.get(luminance, 0, length)
        // Rows may be padded: the source is told the stride and crops to the width.
        val source = PlanarYUVLuminanceSource(
            luminance, plane.rowStride, image.height, 0, 0, image.width, image.height, false,
        )
        // The hub prints its code black on white, but it is made of text: a
        // terminal that ignores the colors, or a copy pasted into a dark
        // one, shows it light-on-dark, which the reader does not look for.
        return read(source) ?: read(source.invert())
    }

    private fun read(source: LuminanceSource): String? =
        try {
            reader.decode(BinaryBitmap(HybridBinarizer(source))).text
        } catch (_: ReaderException) {
            null
        }
}
