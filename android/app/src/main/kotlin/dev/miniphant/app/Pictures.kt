package dev.miniphant.app

import android.graphics.Bitmap
import android.graphics.BitmapFactory

/** The longest side a picture is shown with, in pixels. */
private const val SHOWN_PX = 2000

/**
 * How much to shrink a picture of [width]×[height] while decoding it, a power
 * of two as Android's decoder wants, so that neither side is over [max] pixels
 * more than twice; 0 when the size says it is not a picture at all.
 */
fun pictureSampleSize(width: Int, height: Int, max: Int): Int {
    if (width <= 0 || height <= 0) return 0
    var sample = 1
    while (width / (sample * 2) >= max || height / (sample * 2) >= max) sample *= 2
    return sample
}

/** A picture's bytes as a bitmap of a size fit to show; null when they are no picture Android reads. */
fun decodePicture(bytes: ByteArray, max: Int = SHOWN_PX): Bitmap? {
    val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
    BitmapFactory.decodeByteArray(bytes, 0, bytes.size, bounds)
    val sample = pictureSampleSize(bounds.outWidth, bounds.outHeight, max)
    if (sample == 0) return null
    return BitmapFactory.decodeByteArray(bytes, 0, bytes.size, BitmapFactory.Options().apply { inSampleSize = sample })
}

/** Whether a file of this name is a picture the app shows: one Android decodes, or an SVG. */
fun isPicture(path: String): Boolean =
    path.substringAfterLast('/').substringAfterLast('.', "").lowercase() in setOf("png", "jpg", "jpeg", "gif", "webp", "bmp", "heic", "svg")
