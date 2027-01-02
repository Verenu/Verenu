package com.verenu.app

import java.util.Locale
import kotlin.math.hypot

internal object VerenuPillPlacement {
    const val DEFAULT_POSITION = "field"
    const val DEFAULT_DOCK_POSITION = "screen-bottom"

    const val TARGET_POSITION = "position"
    const val TARGET_DOCK = "dock"

    const val FIELD = "field"

    private const val FREE = "free:"

    private val SCREEN = mapOf(
        "screen-top-left" to Free(0f, 0f), "screen-top" to Free(0.5f, 0f), "screen-top-right" to Free(1f, 0f),
        "screen-left" to Free(0f, 0.5f), "screen-right" to Free(1f, 0.5f),
        "screen-bottom-left" to Free(0f, 1f), "screen-bottom" to Free(0.5f, 1f), "screen-bottom-right" to Free(1f, 1f),
    )
    private val KEYBOARD = mapOf("keyboard-left" to 0f, "keyboard-right" to 1f)

    data class Free(val x: Float, val y: Float)

    data class Box(val left: Int, val top: Int, val right: Int, val bottom: Int) {
        val width get() = right - left
        val height get() = bottom - top
        val empty get() = width <= 0 || height <= 0
        fun intersect(other: Box) =
            Box(maxOf(left, other.left), maxOf(top, other.top), minOf(right, other.right), minOf(bottom, other.bottom))
    }

    data class Spot(val x: Float, val y: Float, val alignX: Float, val alignY: Float, val upright: Boolean = false) {
        fun left(width: Float) = x - alignX * width
        fun top(height: Float) = y - alignY * height
    }

    fun isScreenPosition(position: String) =
        position == "punch-hole" || position in SCREEN || free(position) != null

    fun isKnownPosition(position: String) =
        position == FIELD || position in KEYBOARD || isScreenPosition(position)

    fun followsKeyboard(position: String) = position == FIELD || position in KEYBOARD

    fun sanitizePosition(position: String?): String =
        position?.takeIf { isKnownPosition(it) } ?: DEFAULT_POSITION

    fun sanitizeDockPosition(position: String?): String =
        position?.takeIf { isScreenPosition(it) } ?: DEFAULT_DOCK_POSITION

    fun free(position: String): Free? {
        if (!position.startsWith(FREE)) return null
        val parts = position.removePrefix(FREE).split(',')
        val x = parts.getOrNull(0)?.toFloatOrNull() ?: return null
        val y = parts.getOrNull(1)?.toFloatOrNull() ?: return null
        return if (parts.size == 2 && x in 0f..1f && y in 0f..1f) Free(x, y) else null
    }

    fun freePosition(at: Free) = String.format(Locale.ROOT, "%s%.4f,%.4f", FREE, at.x, at.y)

    fun screenSpot(at: Free, safe: Box): Spot = Spot(
        x = safe.left + at.x * safe.width,
        y = safe.top + at.y * safe.height,
        alignX = at.x,
        alignY = at.y,
        upright = (at.x == 0f || at.x == 1f) && at.y > 0f && at.y < 1f,
    )

    fun screenSpot(position: String, safe: Box): Spot = screenSpot(
        atEdge(
            free(position) ?: SCREEN[position] ?: SCREEN.getValue(DEFAULT_DOCK_POSITION),
            safe.width.toFloat(),
            safe.height.toFloat(),
        ),
        safe,
    )

    fun atEdge(at: Free, roomX: Float, roomY: Float, magnet: Float = 0f): Free {
        val left = at.x * roomX
        val right = roomX - left
        val top = at.y * roomY
        val bottom = roomY - top
        val side = minOf(left, right)
        return if (side <= minOf(top, bottom)) {
            Free(if (right <= left) 1f else 0f, if (top <= magnet) 0f else if (bottom <= magnet) 1f else at.y)
        } else {
            Free(if (left <= magnet) 0f else if (right <= magnet) 1f else at.x, if (top <= bottom) 0f else 1f)
        }
    }

    private fun alongX(left: Float, size: Float, safe: Box): Float {
        val room = safe.width - size
        return if (room <= 0f) 0.5f else ((left - safe.left) / room).coerceIn(0f, 1f)
    }

    fun spotAt(left: Float, y: Float, alignY: Float, size: Float, safe: Box): Spot {
        val along = alongX(left, size, safe)
        return Spot(safe.left + along * safe.width, y, along, alignY)
    }

    fun keyboardSpot(position: String, keyboard: Box, size: Float, gap: Float, safe: Box): Spot {
        val along = KEYBOARD[position] ?: 1f
        val left = keyboard.left + along * (keyboard.width - size)
        return spotAt(left, keyboard.top - gap, 1f, size, safe)
    }

    fun micSpot(mic: Box, size: Float, safe: Box): Spot =
        spotAt((mic.left + mic.right - size) / 2f, (mic.top + mic.bottom) / 2f, 0.5f, size, safe)

    fun fieldSpot(field: Box, size: Float, gap: Float, open: Box, below: Boolean): Spot? {
        val seen = field.intersect(open)
        if (seen.empty) return null
        val fitsAbove = seen.top - gap - size >= open.top
        val fitsBelow = seen.bottom + gap + size <= open.bottom
        val left = if (seen.right * 2 <= open.left + open.right) open.left.toFloat() else open.right - size
        return when {
            fitsBelow && (below || !fitsAbove) -> spotAt(left, seen.bottom + gap, 0f, size, open)
            fitsAbove -> spotAt(left, seen.top - gap, 1f, size, open)
            else -> null
        }
    }

    data class Drop(val target: String, val position: String, val cover: Boolean? = null)

    data class DropContext(
        val safe: Box,
        val docked: Boolean,
        val position: String,
        val covering: Boolean,
        val mic: Box? = null,
        val reach: Float,
        val magnet: Float,
    )

    fun dropFor(from: Box, to: Box, ctx: DropContext, throwX: Float = 0f, throwY: Float = 0f): Drop? {
        if (hypot((to.left - from.left).toFloat(), (to.top - from.top).toFloat()) < ctx.reach) return null
        val mic = ctx.mic
        if (mic != null && !ctx.docked) {
            val x = (to.left + to.right) / 2f
            val y = (to.top + to.bottom) / 2f
            if (hypot(x - (mic.left + mic.right) / 2f, y - (mic.top + mic.bottom) / 2f) < ctx.reach) {
                return if (ctx.covering) null else Drop(TARGET_POSITION, ctx.position, cover = true)
            }
        }
        val roomX = (ctx.safe.width - to.width).coerceAtLeast(1)
        val roomY = (ctx.safe.height - to.height).coerceAtLeast(1)
        val x = ((to.left - ctx.safe.left + throwX) / roomX).coerceIn(0f, 1f)
        val y = ((to.top - ctx.safe.top + throwY) / roomY).coerceIn(0f, 1f)
        val spot = freePosition(atEdge(Free(x, y), roomX.toFloat(), roomY.toFloat(), ctx.magnet))
        return if (ctx.docked && followsKeyboard(ctx.position)) {
            Drop(TARGET_DOCK, spot)
        } else {
            Drop(TARGET_POSITION, spot, cover = if (ctx.covering && !ctx.docked) false else null)
        }
    }
}
