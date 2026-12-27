package dev.mcrate.glass

import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.unit.IntSize
import kotlin.math.*

/// Контур из renderer.rs и glass.wgsl. Вычисляем вершины один раз на линзу, а не на пиксель.
internal fun cornerPoints(radius: Float, smoothing: Float, budget: Float): FloatArray {
    val r = radius.coerceIn(0f, budget.coerceAtLeast(0f))
    val points = FloatArray(19 * 2)
    if (r == 0f) return points
    val s = min(smoothing.coerceIn(0f, 1f), max(0f, budget / r - 1f))
    val p = min((1f + s) * r, budget)
    val quarter = PI.toFloat() / 4f
    val arc = sin(quarter * (1f - s)) * r * sqrt(2f)
    val c = r * tan(quarter * s / 2f) * cos(quarter * s)
    val d = c * tan(quarter * s)
    val b = (p - arc - c - d) / 3f
    val a = 2f * b
    val end = Offset(p - a - b - c, d)
    val theta = atan2(d - r, end.x - r)
    for (i in 0..6) {
        val t = i / 6f
        val u = 1f - t
        val x = u*u*u*p + 3*u*u*t*(p-a) + 3*u*t*t*(p-a-b) + t*t*t*end.x
        val y = t*t*t*d
        points[2*i] = x
        points[2*i+1] = y
        points[36-2*i] = y
        points[37-2*i] = x
    }
    for (i in 1..5) {
        val angle = theta - (4.712389f + 2f * theta) * i / 6f
        points[12+2*i] = r + r * cos(angle)
        points[13+2*i] = r + r * sin(angle)
    }
    return points
}

/// Как в wgpu: базовый размер округляется вверх, последующие уровни — вниз.
internal fun pyramidSizes(screen: IntSize, scale: Float, blurPx: Float): List<IntSize> {
    val w = max(1, ceil(screen.width * scale).toInt())
    val h = max(1, ceil(screen.height * scale).toInt())
    val maxLevel = max(w, h).takeHighestOneBit().countTrailingZeroBits()
    val last = ceil(log2(max(1f, blurPx * scale * .5f))).toInt().coerceAtMost(maxLevel)
    return (0..last).map { IntSize(max(1, w shr it), max(1, h shr it)) }
}
