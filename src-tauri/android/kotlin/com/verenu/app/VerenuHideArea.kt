package com.verenu.app

import android.animation.ValueAnimator
import android.content.Context
import android.graphics.PixelFormat
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
import android.os.Build
import android.util.Log
import android.view.Gravity
import android.view.View
import android.view.WindowManager
import android.view.animation.PathInterpolator
import android.widget.FrameLayout
import android.widget.TextView

/**
 * The gray area at the bottom of the screen that hides the pill when it is
 * dropped there. Android stacks windows in the order they were added, so this
 * one is added before the pill, without a surface, and appears under it.
 */
internal class VerenuHideArea(private val context: Context, private val windowManager: WindowManager) {
    private companion object {
        const val WIDTH_DP = 340
        const val HEIGHT_DP = 88
        val EASE = PathInterpolator(0.2f, 0.9f, 0.25f, 1f)
    }

    private val density = context.resources.displayMetrics.density
    private val background = GradientDrawable().apply { cornerRadius = 28 * density }
    private val label = TextView(context).apply {
        textSize = 16f
        gravity = Gravity.CENTER
        typeface = Typeface.create("sans-serif-medium", Typeface.NORMAL)
        background = this@VerenuHideArea.background
    }
    private val root = FrameLayout(context).apply { visibility = View.GONE }
    private var attached = false
    private var shown = false
    private var gray = 0
    private var tinting: ValueAnimator? = null

    private fun params(height: Int) = WindowManager.LayoutParams(
        WindowManager.LayoutParams.MATCH_PARENT,
        height,
        WindowManager.LayoutParams.TYPE_ACCESSIBILITY_OVERLAY,
        WindowManager.LayoutParams.FLAG_NOT_FOCUSABLE or
            WindowManager.LayoutParams.FLAG_NOT_TOUCHABLE or
            WindowManager.LayoutParams.FLAG_LAYOUT_IN_SCREEN or
            WindowManager.LayoutParams.FLAG_LAYOUT_NO_LIMITS,
        PixelFormat.TRANSLUCENT,
    ).apply {
        gravity = Gravity.BOTTOM or Gravity.LEFT
        if (Build.VERSION.SDK_INT >= 30) fitInsetsTypes = 0
    }

    fun attach() {
        if (attached) return
        root.addView(label, FrameLayout.LayoutParams(FrameLayout.LayoutParams.MATCH_PARENT, FrameLayout.LayoutParams.MATCH_PARENT))
        try {
            windowManager.addView(root, params(1))
            attached = true
        } catch (e: Exception) {
            Log.w(VerenuAccessibilityService.TAG, "cannot add the hide area", e)
        }
    }

    fun detach() {
        if (!attached) return
        attached = false
        shown = false
        label.animate().cancel()
        try {
            windowManager.removeView(root)
        } catch (e: Exception) {
            Log.w(VerenuAccessibilityService.TAG, "hide area already gone", e)
        }
    }

    /** [height] is the part of the screen that hides the pill, and [bottomInset] the system's own bar. */
    fun show(text: String, armed: Boolean, dark: Boolean, height: Int, bottomInset: Int) {
        if (!attached) return
        label.text = text
        val color = when {
            dark -> if (armed) 0xFA5C5B59 else 0xFA3F3E3D
            else -> if (armed) 0xFACAC9C8 else 0xFAE0DFDE
        }
        label.setTextColor(if (dark) 0xFFFFFFFF.toInt() else 0xFF111110.toInt())
        tint(color.toInt(), animated = shown)
        val scale = if (armed) 1.04f else 1f
        if (shown) {
            label.animate().scaleX(scale).scaleY(scale).setDuration(200).setInterpolator(EASE).start()
            return
        }
        shown = true
        val margin = (12 * density).toInt()
        label.layoutParams = FrameLayout.LayoutParams(
            minOf((WIDTH_DP * density).toInt(), context.resources.displayMetrics.widthPixels - margin * 2),
            (HEIGHT_DP * density).toInt(),
            Gravity.BOTTOM or Gravity.CENTER_HORIZONTAL,
        ).apply { bottomMargin = maxOf(margin, bottomInset) }
        root.visibility = View.VISIBLE
        try {
            windowManager.updateViewLayout(root, params(height))
        } catch (e: Exception) {
            Log.w(VerenuAccessibilityService.TAG, "cannot size the hide area", e)
        }
        label.animate().cancel()
        label.alpha = 0f
        label.translationY = if (ValueAnimator.areAnimatorsEnabled()) 32 * density else 0f
        label.scaleX = 0.96f
        label.scaleY = 0.96f
        label.animate().alpha(1f).translationY(0f).scaleX(scale).scaleY(scale).setDuration(240).setStartDelay(0L)
            .setInterpolator(EASE).withEndAction(null).start()
    }

    private fun tint(to: Int, animated: Boolean) {
        val from = gray
        gray = to
        tinting?.cancel()
        if (!animated) return background.setColor(to)
        if (from == to) return
        tinting = ValueAnimator.ofArgb(from, to).apply {
            duration = 160
            addUpdateListener { background.setColor(it.animatedValue as Int) }
            start()
        }
    }

    /** [afterMs] leaves it up while the pill sinks into it. */
    fun hide(afterMs: Long = 0L) {
        if (!shown) return
        shown = false
        label.animate().cancel()
        label.animate().alpha(0f).scaleX(0.96f).scaleY(0.96f).setDuration(180).setStartDelay(afterMs)
            .withEndAction { if (!shown) root.visibility = View.GONE }.start()
    }
}
