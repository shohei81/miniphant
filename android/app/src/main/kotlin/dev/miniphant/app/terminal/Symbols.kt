package dev.miniphant.app.terminal

import android.content.Context
import android.graphics.Canvas
import android.graphics.Matrix
import android.graphics.Paint
import android.graphics.Path
import android.graphics.RectF
import androidx.core.graphics.withTranslation
import dev.miniphant.app.R

/** Whether [codePoint] is an icon of the Nerd Fonts, which `lsd` and many prompts write. No font of Android's has them. */
fun isSymbol(codePoint: Int): Boolean =
    codePoint in 0xE000..0xF8FF || codePoint in 0xF0000..0xF1FFF || codePoint in 0x23FB..0x23FE || codePoint == 0x2B58

/** The arrows and curves between the parts of a prompt. */
private val separators = 0xE0B0..0xE0BF

/** How high an icon is, as part of a row: a little more than a capital letter. */
private const val ICON_HEIGHT = 0.75f

/** How much of an icon is above the line the text stands on. */
private const val ABOVE_LINE = 0.8f

/** Draws the icons of the Nerd Fonts into the cells of a terminal, from version 3.5.1 of their `SymbolsNerdFontMono-Regular.ttf`. */
class Symbols(context: Context) {
    private val paint = Paint(Paint.ANTI_ALIAS_FLAG).apply { typeface = context.resources.getFont(R.font.symbols_nerd_font_mono) }

    /** The separators drawn so far, one unit wide and high. */
    private val shapes = HashMap<String, Path>()

    /** Draws [symbol] with the colour of [like] into the cell at [x] and [y], or over it to the right where it has [room]. */
    fun draw(canvas: Canvas, symbol: String, x: Float, y: Float, cell: Float, height: Float, room: Float, like: Paint) {
        paint.color = like.color
        if (symbol.codePointAt(0) in separators) {
            // They fill the cell, and reach a little into those beside it: no seam shows.
            canvas.withTranslation(x - 0.5f, y) {
                scale(cell + 1f, height)
                drawPath(shapes.getOrPut(symbol) { shapeOf(symbol) }, paint)
            }
            return
        }
        // Every icon stands in a square as wide as the text size.
        val size = minOf(room, height * ICON_HEIGHT)
        paint.textSize = size
        canvas.drawText(symbol, x, y + (height - size) / 2 + size * ABOVE_LINE, paint)
    }

    private fun shapeOf(symbol: String): Path {
        paint.textSize = 100f
        val path = Path()
        paint.getTextPath(symbol, 0, symbol.length, 0f, 0f, path)
        val bounds = RectF()
        @Suppress("DEPRECATION") // The other one came with Android 15.
        path.computeBounds(bounds, true)
        path.transform(Matrix().apply { setRectToRect(bounds, RectF(0f, 0f, 1f, 1f), Matrix.ScaleToFit.FILL) })
        return path
    }
}
