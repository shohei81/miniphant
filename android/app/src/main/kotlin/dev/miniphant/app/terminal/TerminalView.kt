package dev.miniphant.app.terminal

import android.annotation.SuppressLint
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.Rect
import android.graphics.Typeface
import android.icu.lang.UCharacter
import android.icu.lang.UProperty
import android.text.InputType
import android.view.ActionMode
import android.view.GestureDetector
import android.view.KeyEvent
import android.view.Menu
import android.view.MenuItem
import android.view.MotionEvent
import android.view.ScaleGestureDetector
import android.view.View
import android.view.accessibility.AccessibilityNodeInfo
import android.view.inputmethod.BaseInputConnection
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputConnection
import android.view.inputmethod.InputMethodManager
import android.widget.OverScroller
import androidx.core.graphics.withClip
import dev.miniphant.app.R
import kotlin.math.abs
import kotlin.math.ceil
import kotlin.math.floor
import kotlin.math.roundToInt
import uniffi.mphant_ffi.CursorShape
import uniffi.mphant_ffi.ScreenRun
import uniffi.mphant_ffi.ScreenSize
import uniffi.mphant_ffi.Typing

/** How the lines of a terminal are laid into the view. */
enum class Layout {
    /** The terminal takes the size of the view, at the text size chosen. */
    Fit,

    /** The terminal keeps the size it has, as wide as the view unless zoomed. */
    AsIs,

    /** Only some rows, as wide as the view; the view is as tall as they are. */
    Part,
}

/** The colours a terminal is drawn in where its program chooses none. */
data class TerminalColors(val ink: Int, val background: Int, val selection: Int)

/**
 * Draws a [Terminal] and types into it: from the on-screen keyboard, with
 * what a Japanese one composes shown at the cursor until it is chosen, and
 * from a hardware keyboard. A drag scrolls back, or scrolls the program that
 * has the whole screen; a pinch changes the text size; a long press selects.
 */
@SuppressLint("ViewConstructor")
class TerminalView(context: Context) : View(context) {
    /** The text size a pinch chose, in pixels; null goes back to the default of the layout. */
    var textSize: Float? = null
        set(value) {
            if (field != value) {
                field = value
                measureCells()
            }
        }

    var onTextSize: (Float) -> Unit = {}

    /** Whether the view shows the newest line. */
    var onFollowing: (Boolean) -> Unit = {}

    var layout = Layout.Fit
        set(value) {
            if (field != value) {
                field = value
                back = 0f
                side = 0f
                requestLayout()
                measureCells()
            }
        }

    /** The rows shown in [Layout.Part], counted from the oldest kept. */
    var part = IntRange.EMPTY
        set(value) {
            if (field == value) return
            // Only a change of its height changes the view's.
            if (field.count() != value.count()) requestLayout()
            field = value
            measureCells()
        }

    /** Whether typing reaches the session; a read-only phone only looks. */
    var writable = false

    var colors = TerminalColors(0, 0, 0)
        set(value) {
            field = value
            invalidate()
        }

    var terminal: Terminal? = null
        set(value) {
            if (field === value) return
            field?.unwatch(changed)
            field = value
            readAt = -1
            widest = 0
            if (isAttachedToWindow) value?.watch(changed)
            measureCells()
        }

    private val density = resources.displayMetrics.density
    private val scaled = resources.displayMetrics.scaledDensityOf(resources.configuration.fontScale)
    private val paint = Paint(Paint.ANTI_ALIAS_FLAG or Paint.SUBPIXEL_TEXT_FLAG)
    private val shapes = Paint(Paint.ANTI_ALIAS_FLAG)
    private val plain = Typeface.MONOSPACE
    private val bold = Typeface.create(Typeface.MONOSPACE, Typeface.BOLD)
    private val symbols by lazy(LazyThreadSafetyMode.NONE) { Symbols(context) }
    private var cellWidth = 1f
    private var cellHeight = 1f
    private var ascent = 0f

    /** How far the view is scrolled up from the newest line, and to the right, in pixels. */
    private var back = 0f
    private var side = 0f
    private var lastTotal = 0
    private var widest = 0
    private var widestOf = 0

    /** The lines last read, with what they were read for. */
    private var lines = emptyList<List<ScreenRun>>()
    private var readAt = -1
    private var readFirst = 0
    private var readCount = 0

    /** What the keyboard composes and has not decided on. */
    private var composing = ""

    /** What of the word the keyboard is at is in the terminal already. */
    private var sent = ""
    private var typing: Typing? = null

    private val changed: () -> Unit = {
        val total = terminal?.total ?: 0
        // Reading further up, the lines stay where they are as new ones come.
        if (back > 0f && total > lastTotal) back += (total - lastTotal) * cellHeight
        lastTotal = total
        if (layout != Layout.Fit) measureCells()
        val now = terminal?.state?.typing
        if (now != typing) {
            val matters = now.variation != typing.variation
            typing = now
            if (matters && hasFocus()) keyboard().restartInput(this)
        }
        clampScroll()
        invalidate()
    }

    init {
        isFocusable = true
        isFocusableInTouchMode = true
        // The ring Android draws around what has the focus says nothing here: the cursor does.
        defaultFocusHighlightEnabled = false
        contentDescription = resources.getString(R.string.terminal_screen)
    }

    override fun onAttachedToWindow() {
        super.onAttachedToWindow()
        terminal?.watch(changed)
        changed()
        // A hardware keyboard types at once; the on-screen one comes with a tap.
        if (layout != Layout.Part) requestFocus()
    }

    override fun onDetachedFromWindow() {
        terminal?.unwatch(changed)
        selecting?.finish()
        super.onDetachedFromWindow()
    }

    private fun keyboard(): InputMethodManager = context.getSystemService(InputMethodManager::class.java)

    fun showKeyboard() {
        requestFocus()
        keyboard().showSoftInput(this, 0)
    }

    /** Takes the size of this phone back, when another device has it. */
    var onTouch: () -> Unit = {}

    fun toLatest() {
        scroller.forceFinished(true)
        back = 0f
        onFollowing(true)
        invalidate()
    }

    // ------------------------------------------------------------ measures

    private val rowsShown: IntRange
        get() {
            val total = terminal?.total ?: 0
            return if (layout == Layout.Part) maxOf(0, part.first)..minOf(part.last, total - 1) else 0 until total
        }

    private fun Paint.cell(size: Float): Float {
        textSize = size
        return measureText("MMMMMMMMMM") / 10
    }

    /**
     * How far the rows of [part] have reached to the right so far: the terminal
     * of a desktop is mostly empty there, and would make their text too small.
     * It gets less only with the terminal, so that the text does not grow and shrink with each line.
     */
    private fun columnsUsed(): Int {
        val columns = terminal?.state?.cols?.toInt() ?: 0
        if (columns != widestOf) widest = 0
        widestOf = columns
        val shown = rowsShown
        if (!shown.isEmpty()) {
            for (line in read(shown.first, shown.count())) {
                var end = 0
                var at = 0
                for (run in line) {
                    at += run.cells.toInt()
                    if (run.text.isNotBlank()) end = at
                }
                widest = maxOf(widest, end)
            }
        }
        return widest
    }

    /** Settles the text size and with it the size of a cell, and gives the terminal the size that fits. */
    private fun measureCells() {
        if (width == 0) return
        paint.typeface = plain
        val columns = if (layout == Layout.Part) columnsUsed() else terminal?.state?.cols?.toInt() ?: 0
        val chosen = textSize
        val size = when {
            layout == Layout.Fit -> chosen ?: (DEFAULT_SP * scaled)
            layout == Layout.AsIs && chosen != null -> chosen
            columns == 0 -> DEFAULT_SP * scaled
            else -> {
                val unit = paint.cell(100f) / 100f
                (width / (columns * unit)).coerceIn(NARROWEST_SP * scaled, DEFAULT_SP * scaled)
            }
        }
        val before = cellHeight
        cellWidth = paint.cell(size)
        val metrics = paint.fontMetrics
        cellHeight = ceil(metrics.descent - metrics.ascent)
        ascent = -metrics.ascent
        if (layout == Layout.Part && cellHeight != before) post(::requestLayout)
        if (layout == Layout.Fit) {
            removeCallbacks(fitting)
            // A keyboard sliding in passes through many heights; only the last counts.
            postDelayed(fitting, FIT_MILLIS)
        }
        clampScroll()
        invalidate()
    }

    private val fitting = Runnable {
        if (layout == Layout.Fit && width > 0 && height > 0) {
            terminal?.fit(
                ScreenSize(
                    (width / cellWidth).toInt().coerceIn(MIN_COLUMNS, 500).toUShort(),
                    (height / cellHeight).toInt().coerceIn(MIN_ROWS, 300).toUShort(),
                ),
            )
        }
    }

    override fun onMeasure(widthSpec: Int, heightSpec: Int) {
        if (layout != Layout.Part) {
            super.onMeasure(widthSpec, heightSpec)
            return
        }
        val wanted = (rowsShown.count() * cellHeight).roundToInt()
        setMeasuredDimension(MeasureSpec.getSize(widthSpec), resolveSize(wanted, heightSpec))
    }

    override fun onSizeChanged(w: Int, h: Int, oldw: Int, oldh: Int) {
        measureCells()
    }

    private val maxBack: Float get() = (rowsShown.count() * cellHeight - height).coerceAtLeast(0f)
    private val maxSide: Float get() = ((terminal?.state?.cols?.toInt() ?: 0) * cellWidth - width).coerceAtLeast(0f)

    private fun clampScroll() {
        back = back.coerceIn(0f, maxBack)
        side = side.coerceIn(0f, maxSide)
    }

    /** Where the first of [rowsShown] starts, in the view. */
    private val origin: Float get() = -(maxBack - back)

    // ------------------------------------------------------------ drawing

    private fun read(first: Int, count: Int): List<List<ScreenRun>> {
        val terminal = terminal ?: return emptyList()
        if (readAt != terminal.revision || readFirst != first || readCount != count) {
            lines = terminal.rows(first, count)
            readAt = terminal.revision
            readFirst = first
            readCount = count
        }
        return lines
    }

    override fun onDraw(canvas: Canvas) {
        canvas.drawColor(colors.background)
        val shown = rowsShown
        if (shown.isEmpty()) return
        val top = origin
        // At the newest line only whole lines show, as in any terminal; while scrolling they slide.
        val cut = -top / cellHeight
        val first = shown.first + (if (back == 0f) ceil(cut - 0.01f) else floor(cut)).toInt().coerceAtLeast(0)
        val last = (shown.first + floor((height - top) / cellHeight).toInt()).coerceAtMost(shown.last)
        if (last < first) return
        for ((index, line) in read(first, last - first + 1).withIndex()) {
            val row = first + index
            drawLine(canvas, line, row, top + (row - shown.first) * cellHeight)
        }
        drawCursor(canvas, shown, top)
    }

    private fun drawLine(canvas: Canvas, line: List<ScreenRun>, row: Int, y: Float) {
        eachRun(line) { run, x, end, _ ->
            val behind = run.bg?.let(::opaque) ?: if (run.inverse) colors.ink else null
            if (behind != null) {
                shapes.color = behind
                canvas.drawRect(x, y, end, y + cellHeight, shapes)
            }
        }
        val marked = selection
        if (marked != null && row in marked.top..marked.bottom) {
            val from = if (row == marked.top) marked.left * cellWidth - side else 0f
            val to = if (row == marked.bottom) (marked.right + 1) * cellWidth - side else width.toFloat()
            shapes.color = colors.selection
            canvas.drawRect(from, y, to, y + cellHeight, shapes)
        }
        eachRun(line) { run, x, _, next -> drawRun(canvas, run, x, y, next) }
    }

    /** The runs of [line] that are in view, with where each starts and ends, and the one after it. */
    private inline fun eachRun(line: List<ScreenRun>, visit: (run: ScreenRun, x: Float, end: Float, next: ScreenRun?) -> Unit) {
        var x = -side
        for ((index, run) in line.withIndex()) {
            val end = x + run.cells.toInt() * cellWidth
            if (end > 0 && x < width) visit(run, x, end, line.getOrNull(index + 1))
            x = end
        }
    }

    private fun drawRun(canvas: Canvas, run: ScreenRun, x: Float, y: Float, next: ScreenRun?, over: Int? = null) {
        val color = over ?: run.fg?.let(::opaque) ?: if (run.inverse) colors.background else colors.ink
        paint.color = color
        if (run.dim) paint.alpha = DIM_ALPHA
        paint.typeface = if (run.bold) bold else plain
        paint.textSkewX = if (run.italic) -0.2f else 0f
        val text = run.text
        if (text.all { it.code in 32..126 }) {
            if (text.isNotBlank()) canvas.drawText(text, x, y + ascent, paint)
        } else {
            var at = x
            eachCell(text, ::isWide) { start, end, cells ->
                val c = text[start]
                val arms = armsOf(c)
                val part = blockOf(c)
                when {
                    c == ' ' -> {}
                    arms != null -> drawArms(canvas, arms, at, y)
                    part != null -> canvas.drawRect(
                        at + part[0] * cellWidth,
                        y + part[1] * cellHeight,
                        at + part[2] * cellWidth,
                        y + part[3] * cellHeight,
                        paint,
                    )
                    isSymbol(text.codePointAt(start)) -> {
                        // An icon may take the blank after it as well.
                        val follows = if (end < text.length) text[end] else next?.text?.firstOrNull() ?: ' '
                        val room = if (follows == ' ') cellWidth * 2 else cellWidth
                        symbols.draw(canvas, text.substring(start, end), at, y, cellWidth, cellHeight, room, paint)
                    }
                    else -> {
                        // A glyph of another font may be wider than its cells; it is narrowed rather than cut.
                        val room = cells * cellWidth
                        val sign = if (end - start == 1) signOf(c) else null
                        val shape = sign ?: text
                        val from = if (sign == null) start else 0
                        val to = if (sign == null) end else sign.length
                        val wide = paint.measureText(shape, from, to)
                        if (wide > room * 1.02f) paint.textScaleX = room / wide
                        canvas.drawText(shape, from, to, at, y + ascent, paint)
                        paint.textScaleX = 1f
                    }
                }
                at += cells * cellWidth
            }
        }
        val stroke = maxOf(1f, density)
        val end = x + run.cells.toInt() * cellWidth
        if (run.underline) canvas.drawRect(x, y + cellHeight - stroke, end, y + cellHeight, paint)
        if (run.strike) canvas.drawRect(x, y + cellHeight / 2, end, y + cellHeight / 2 + stroke, paint)
    }

    private fun drawArms(canvas: Canvas, arms: Arms, x: Float, y: Float) {
        val light = maxOf(1f, (cellWidth / 8).roundToInt().toFloat())
        val cx = (x + cellWidth / 2).roundToInt().toFloat()
        val cy = (y + cellHeight / 2).roundToInt().toFloat()
        // Each arm reaches a little past the centre, so that corners close.
        val double = arms.left == 3 || arms.up == 3 || arms.right == 3 || arms.down == 3
        val reach = if (double) light * 2 else light / 2
        eachStroke(arms.left, light) { o, h -> canvas.drawRect(x, cy + o - h, cx + reach, cy + o + h, paint) }
        eachStroke(arms.right, light) { o, h -> canvas.drawRect(cx - reach, cy + o - h, x + cellWidth, cy + o + h, paint) }
        eachStroke(arms.up, light) { o, h -> canvas.drawRect(cx + o - h, y, cx + o + h, cy + reach, paint) }
        eachStroke(arms.down, light) { o, h -> canvas.drawRect(cx + o - h, cy - reach, cx + o + h, y + cellHeight, paint) }
    }

    /** The strokes an arm of [weight] is drawn with: how far each is off its middle, and half its width. */
    private inline fun eachStroke(weight: Int, light: Float, draw: (offset: Float, half: Float) -> Unit) {
        when (weight) {
            1 -> draw(0f, light / 2)
            2 -> draw(0f, light)
            3 -> {
                draw(-light * 1.5f, light / 2)
                draw(light * 1.5f, light / 2)
            }
        }
    }

    private fun drawCursor(canvas: Canvas, shown: IntRange, top: Float) {
        val cursor = terminal?.cursor ?: return
        val row = cursor.row.toInt()
        if (row !in shown) return
        val x = cursor.col.toInt() * cellWidth - side
        val y = top + (row - shown.first) * cellHeight
        if (composing.isNotEmpty()) {
            paint.typeface = plain
            paint.textSkewX = 0f
            paint.color = colors.ink
            val wide = paint.measureText(composing)
            val left = x.coerceAtMost(width - wide).coerceAtLeast(0f)
            shapes.color = colors.background
            canvas.drawRect(left, y, left + wide, y + cellHeight, shapes)
            canvas.drawText(composing, left, y + ascent, paint)
            canvas.drawRect(left, y + cellHeight - density, left + wide, y + cellHeight, paint)
            return
        }
        shapes.color = colors.ink
        val thick = maxOf(2f, 1.5f * density)
        when (cursor.shape) {
            CursorShape.BAR -> canvas.drawRect(x, y, x + thick, y + cellHeight, shapes)
            CursorShape.UNDERLINE -> canvas.drawRect(x, y + cellHeight - thick, x + cellWidth, y + cellHeight, shapes)
            CursorShape.BLOCK -> {
                canvas.drawRect(x, y, x + cellWidth, y + cellHeight, shapes)
                // The character under it, in the colour of the ground.
                val line = lines.getOrNull(row - readFirst) ?: return
                canvas.withClip(x, y, x + cellWidth, y + cellHeight) {
                    eachRun(line) { run, start, end, next ->
                        if (start < x + cellWidth && end > x) drawRun(canvas, run, start, y, next, over = colors.background)
                    }
                }
            }
        }
    }

    private fun opaque(rgb: UInt): Int = rgb.toInt() or (0xFF shl 24)

    // ------------------------------------------------------------ touch

    private val scroller = OverScroller(context)
    private var flungTo = 0

    /** What a program's own scrolling is still owed, in pixels. */
    private var owed = 0f

    private fun scrollBy(pixels: Float) {
        val terminal = terminal ?: return
        // From the scrollback a drag always moves the scrollback.
        if (layout != Layout.Part && back == 0f && writable) {
            owed += pixels
            val whole = (owed / cellHeight).toInt()
            if (whole == 0) return
            if (terminal.scroll(-whole)) {
                owed -= whole * cellHeight
                return
            }
            back = owed
            owed = 0f
        } else {
            back += pixels
        }
        clampScroll()
        onFollowing(back == 0f)
        invalidate()
    }

    override fun computeScroll() {
        if (scroller.computeScrollOffset()) {
            val moved = scroller.currY - flungTo
            flungTo = scroller.currY
            scrollBy(moved.toFloat())
            postInvalidateOnAnimation()
        }
    }

    private val gestures = GestureDetector(
        context,
        object : GestureDetector.SimpleOnGestureListener() {
            override fun onDown(e: MotionEvent): Boolean {
                scroller.forceFinished(true)
                owed = 0f
                onTouch()
                return true
            }

            override fun onSingleTapUp(e: MotionEvent): Boolean {
                if (selecting != null) selecting?.finish() else if (writable) showKeyboard()
                return true
            }

            override fun onScroll(e1: MotionEvent?, e2: MotionEvent, dx: Float, dy: Float): Boolean {
                if (selecting != null) return true
                if (maxSide > 0f && abs(dx) > abs(dy)) {
                    side = (side + dx).coerceIn(0f, maxSide)
                    invalidate()
                } else {
                    scrollBy(-dy)
                }
                return true
            }

            override fun onFling(e1: MotionEvent?, e2: MotionEvent, vx: Float, vy: Float): Boolean {
                if (selecting != null || abs(vy) < abs(vx)) return true
                flungTo = 0
                scroller.fling(0, 0, 0, vy.toInt(), 0, 0, Int.MIN_VALUE, Int.MAX_VALUE)
                postInvalidateOnAnimation()
                return true
            }

            override fun onLongPress(e: MotionEvent) = select(e.x, e.y)
        },
    )

    private val pinches = ScaleGestureDetector(
        context,
        object : ScaleGestureDetector.SimpleOnScaleGestureListener() {
            override fun onScaleBegin(detector: ScaleGestureDetector): Boolean = layout != Layout.Part

            override fun onScale(detector: ScaleGestureDetector): Boolean {
                val now = textSize ?: paint.textSize
                textSize = (now * detector.scaleFactor).coerceIn(SMALLEST_SP * scaled, LARGEST_SP * scaled)
                return true
            }

            override fun onScaleEnd(detector: ScaleGestureDetector) {
                textSize?.let(onTextSize)
            }
        },
    )

    @SuppressLint("ClickableViewAccessibility") // A tap is handled by [gestures]; performClick stands for it.
    override fun onTouchEvent(event: MotionEvent): Boolean {
        if (event.actionMasked == MotionEvent.ACTION_DOWN) parent.requestDisallowInterceptTouchEvent(layout != Layout.Part)
        pinches.onTouchEvent(event)
        if (!pinches.isInProgress) gestures.onTouchEvent(event)
        if (selecting != null && event.actionMasked == MotionEvent.ACTION_MOVE) extend(event.x, event.y)
        if (event.actionMasked == MotionEvent.ACTION_UP) selecting?.invalidateContentRect()
        return true
    }

    override fun performClick(): Boolean {
        super.performClick()
        if (writable) showKeyboard()
        return true
    }

    /** A mouse wheel or a trackpad. */
    override fun onGenericMotionEvent(event: MotionEvent): Boolean {
        if (event.actionMasked != MotionEvent.ACTION_SCROLL) return super.onGenericMotionEvent(event)
        scrollBy(event.getAxisValue(MotionEvent.AXIS_VSCROLL) * WHEEL_LINES * cellHeight)
        return true
    }

    // ------------------------------------------------------------ selection

    /** Cells from [left] of line [top] to [right] of line [bottom], both included. */
    private class Selection(val top: Int, val left: Int, val bottom: Int, val right: Int)

    private var anchor: Selection? = null
    private var selection: Selection? = null
    private var selecting: ActionMode? = null

    private fun columnAt(x: Float): Int = ((x + side) / cellWidth).toInt().coerceIn(0, maxOf(0, (terminal?.state?.cols?.toInt() ?: 1) - 1))

    private fun rowAt(y: Float): Int {
        val shown = rowsShown
        return (shown.first + floor((y - origin) / cellHeight).toInt()).coerceIn(shown.first, maxOf(shown.first, shown.last))
    }

    private fun select(x: Float, y: Float) {
        val terminal = terminal ?: return
        val row = rowAt(y)
        val word = wordAt(terminal.rows(row, 1).firstOrNull().orEmpty(), columnAt(x), ::isWide)
        anchor = Selection(row, word.first, row, word.last)
        selection = anchor
        selecting = startActionMode(actions, ActionMode.TYPE_FLOATING)
        invalidate()
    }

    private fun extend(x: Float, y: Float) {
        val from = anchor ?: return
        val row = rowAt(y)
        val column = columnAt(x)
        selection = when {
            row < from.top || (row == from.top && column < from.left) -> Selection(row, column, from.bottom, from.right)
            row > from.bottom || column > from.right -> Selection(from.top, from.left, row, column)
            else -> from
        }
        invalidate()
    }

    private fun selected(): String {
        val marked = selection ?: return ""
        return terminal?.rows(marked.top, marked.bottom - marked.top + 1).orEmpty().withIndex().joinToString("\n") { (index, line) ->
            val row = marked.top + index
            textIn(
                line,
                if (row == marked.top) marked.left else 0,
                if (row == marked.bottom) marked.right + 1 else Int.MAX_VALUE,
                ::isWide,
            )
        }
    }

    private val actions = object : ActionMode.Callback2() {
        override fun onCreateActionMode(mode: ActionMode, menu: Menu): Boolean {
            menu.add(Menu.NONE, COPY, 0, android.R.string.copy)
            if (writable) menu.add(Menu.NONE, PASTE, 1, android.R.string.paste)
            return true
        }

        override fun onPrepareActionMode(mode: ActionMode, menu: Menu): Boolean = false

        override fun onActionItemClicked(mode: ActionMode, item: MenuItem): Boolean {
            when (item.itemId) {
                COPY -> context.getSystemService(ClipboardManager::class.java)
                    .setPrimaryClip(ClipData.newPlainText(resources.getString(R.string.terminal_screen), selected()))
                PASTE -> pasteClipboard()
            }
            mode.finish()
            return true
        }

        override fun onDestroyActionMode(mode: ActionMode) {
            selecting = null
            selection = null
            anchor = null
            invalidate()
        }

        override fun onGetContentRect(mode: ActionMode, view: View, out: Rect) {
            val marked = selection ?: return super.onGetContentRect(mode, view, out)
            val top = origin + (marked.top - rowsShown.first) * cellHeight
            val bottom = origin + (marked.bottom - rowsShown.first + 1) * cellHeight
            out.set(0, top.toInt().coerceIn(0, height), width, bottom.toInt().coerceIn(0, height))
        }
    }

    // ------------------------------------------------------------ typing

    fun pasteClipboard() {
        val clip = context.getSystemService(ClipboardManager::class.java).primaryClip ?: return
        if (clip.itemCount == 0) return
        toLatest()
        terminal?.paste(clip.getItemAt(0).coerceToText(context).toString())
    }

    private fun type(text: String) {
        if (!writable) return
        toLatest()
        // The keyboard's own Enter may arrive as a character.
        text.split('\n').forEachIndexed { index, line ->
            if (index > 0) terminal?.press("enter")
            terminal?.type(line)
        }
    }

    private fun press(key: String, ctrl: Boolean = false, alt: Boolean = false, shift: Boolean = false) {
        if (!writable) return
        toLatest()
        // Whoever asked for it: a keyboard takes letters back by itself, too.
        if (key == "backspace") sent = shortened(sent)
        terminal?.press(key, ctrl, alt, shift)
    }

    override fun onKeyDown(code: Int, event: KeyEvent): Boolean {
        if (!writable || event.isSystem) return super.onKeyDown(code, event)
        val ctrl = event.isCtrlPressed
        // The right Alt key of many layouts types characters; what it types below says which it was.
        val alt = event.isAltPressed
        val name = keyName(code)
        if (name != null) {
            press(name, ctrl, alt, event.isShiftPressed)
            return true
        }
        if (code == KeyEvent.KEYCODE_V && (event.isMetaPressed || (ctrl && event.isShiftPressed))) {
            pasteClipboard()
            return true
        }
        if (event.isMetaPressed) return super.onKeyDown(code, event)
        val typed = event.getUnicodeChar(event.metaState and KeyEvent.META_CTRL_MASK.inv())
        if (alt && !ctrl && typed != 0 && typed != event.getUnicodeChar(event.metaState and ALT_AND_CTRL.inv())) {
            type(String(Character.toChars(typed)))
            return true
        }
        val char = event.getUnicodeChar(event.metaState and ALT_AND_CTRL.inv())
        if (char == 0 || char and android.view.KeyCharacterMap.COMBINING_ACCENT != 0) return super.onKeyDown(code, event)
        val text = String(Character.toChars(char))
        if (ctrl || alt) press(text, ctrl, alt) else type(text)
        return true
    }

    override fun onCheckIsTextEditor(): Boolean = true

    override fun onCreateInputConnection(info: EditorInfo): InputConnection {
        info.inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS or typing.variation
        info.imeOptions = EditorInfo.IME_FLAG_NO_FULLSCREEN or EditorInfo.IME_FLAG_NO_EXTRACT_UI or EditorInfo.IME_ACTION_NONE
        composing = ""
        sent = ""
        return Typist()
    }

    /**
     * What the on-screen keyboard types. A keyboard that composes from
     * scratch, as Japanese ones do, keeps its text here until it is chosen;
     * the words others guess at while typing go out letter by letter and are
     * corrected by taking letters back.
     */
    private inner class Typist : BaseInputConnection(this, false) {
        private val holds: Boolean
            get() = keyboard().currentInputMethodSubtype?.languageTag?.substringBefore('-') in composed

        private fun correct(text: String) {
            val (extra, rest) = correction(sent, text)
            repeat(extra) { press("backspace") }
            type(rest)
        }

        override fun setComposingText(text: CharSequence, cursor: Int): Boolean {
            if (holds) {
                composing = text.toString()
                toLatest()
            } else {
                correct(text.toString())
                sent = text.toString()
            }
            return true
        }

        override fun commitText(text: CharSequence, cursor: Int): Boolean {
            composing = ""
            correct(text.toString())
            sent = ""
            invalidate()
            return true
        }

        override fun finishComposingText(): Boolean {
            val held = composing
            composing = ""
            sent = ""
            type(held)
            invalidate()
            return true
        }

        override fun deleteSurroundingText(before: Int, after: Int): Boolean {
            repeat(before) { press("backspace") }
            repeat(after) { press("delete") }
            return true
        }

        override fun deleteSurroundingTextInCodePoints(before: Int, after: Int): Boolean = deleteSurroundingText(before, after)

        override fun performEditorAction(action: Int): Boolean {
            press("enter")
            return true
        }

        override fun getTextBeforeCursor(length: Int, flags: Int): CharSequence = ""

        override fun getTextAfterCursor(length: Int, flags: Int): CharSequence = ""
    }

    // ------------------------------------------------------------ screen readers

    /** Has what is on the screen now after what it is, for a reader to go through its words and lines. */
    override fun onInitializeAccessibilityNodeInfo(info: AccessibilityNodeInfo) {
        val rows = terminal?.state?.rows?.toInt() ?: 0
        val total = terminal?.total ?: 0
        val shown = terminal?.rows(maxOf(0, total - rows), rows).orEmpty().joinToString("\n") { textIn(it, 0, Int.MAX_VALUE, ::isWide) }
        val spoken = "${resources.getString(R.string.terminal_screen)}\n${shown.trimEnd()}"
        // Told of a change, a reader asks again.
        if (contentDescription != spoken) contentDescription = spoken
        super.onInitializeAccessibilityNodeInfo(info)
    }

    companion object {
        /** The size a terminal has in a space of [width] by [height] pixels at the text size [text], or the default one. */
        fun sizeIn(context: Context, width: Int, height: Int, text: Float?): ScreenSize {
            val metrics = context.resources.displayMetrics
            val paint = Paint().apply {
                typeface = Typeface.MONOSPACE
                textSize = text ?: (DEFAULT_SP * metrics.scaledDensityOf(context.resources.configuration.fontScale))
            }
            val line = paint.fontMetrics.let { ceil(it.descent - it.ascent) }
            return ScreenSize(
                (width / (paint.measureText("MMMMMMMMMM") / 10)).toInt().coerceIn(MIN_COLUMNS, 500).toUShort(),
                (height / line).toInt().coerceIn(MIN_ROWS, 300).toUShort(),
            )
        }

        private const val DEFAULT_SP = 12f
        private const val SMALLEST_SP = 5f

        /** How small the text gets by itself so that a wide terminal fits; what still does not is scrolled to. */
        private const val NARROWEST_SP = 7f
        private const val LARGEST_SP = 28f
        private const val FIT_MILLIS = 150L
        private const val MIN_COLUMNS = 20
        private const val MIN_ROWS = 4
        private const val DIM_ALPHA = 150
        private const val WHEEL_LINES = 3
        private const val COPY = 1
        private const val PASTE = 2
        private const val ALT_AND_CTRL = KeyEvent.META_CTRL_MASK or KeyEvent.META_ALT_MASK

        /** The languages whose keyboards compose text before it is chosen. */
        private val composed = setOf("ja", "zh", "ko")
    }
}

/** The kind of text a keyboard is asked for. Commands are to stay as they are typed, which keyboards do only with an address. */
private val Typing?.variation: Int
    get() = when (this) {
        // Keys are commands themselves: plain letters.
        Typing.NORMAL -> InputType.TYPE_TEXT_VARIATION_VISIBLE_PASSWORD
        Typing.PLAIN, Typing.INSERT -> InputType.TYPE_TEXT_VARIATION_NORMAL
        else -> InputType.TYPE_TEXT_VARIATION_URI
    }

/** Pixels of a text size of 1 sp. */
private fun android.util.DisplayMetrics.scaledDensityOf(fontScale: Float): Float = density * fontScale

/** Whether the character takes two columns, as Unicode's East Asian width has it. */
private fun isWide(codePoint: Int): Boolean {
    if (codePoint < 0x1100) return false
    val width = UCharacter.getIntPropertyValue(codePoint, UProperty.EAST_ASIAN_WIDTH)
    return width == UCharacter.EastAsianWidth.WIDE || width == UCharacter.EastAsianWidth.FULLWIDTH
}
