package dev.miniphant.app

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

/** The bytes start as a JPEG does; anything else is not decoded. */
fun looksLikeJpeg(bytes: ByteArray): Boolean =
    bytes.size > 3 && bytes[0] == 0xFF.toByte() && bytes[1] == 0xD8.toByte() && bytes[2] == 0xFF.toByte()
