package com.verenu.app

import android.content.Context
import android.graphics.Canvas
import android.graphics.Paint
import android.util.AttributeSet
import android.view.View
import kotlin.math.sqrt

/** The last few microphone levels as bars, newest on the right. */
class VerenuLevelView(context: Context, attrs: AttributeSet?) : View(context, attrs) {
    private val levels = FloatArray(28)
    private val paint = Paint(Paint.ANTI_ALIAS_FLAG).apply { color = context.getColor(R.color.verenu_dictate_ink) }

    fun push(level: Float) {
        System.arraycopy(levels, 1, levels, 0, levels.size - 1)
        levels[levels.size - 1] = sqrt(level.coerceIn(0f, 1f))
        invalidate()
    }

    override fun onDraw(canvas: Canvas) {
        val step = width.toFloat() / levels.size
        val bar = step * 0.45f
        for ((index, level) in levels.withIndex()) {
            val half = (height * level).coerceIn(bar, height.toFloat()) / 2f
            val left = index * step
            canvas.drawRoundRect(left, height / 2f - half, left + bar, height / 2f + half, bar / 2f, bar / 2f, paint)
        }
    }
}
