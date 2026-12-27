package dev.mcrate.glass

import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.unit.IntSize
import kotlin.math.*

/// Первая половина угла до диагонали. Зеркальную часть восстанавливаем в шейдере.
/// На таком же числе вершин получаем вдвое больше отсчётов кривой Безье.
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
    for (i in 0..12) {
        val t = i / 12f
        val u = 1f - t
        val x = u*u*u*p + 3*u*u*t*(p-a) + 3*u*t*t*(p-a-b) + t*t*t*end.x
        val y = t*t*t*d
        points[2*i] = x
        points[2*i+1] = y
    }
    for (i in 1..6) {
        val angle = theta - (4.712389f + 2f * theta) * i / 12f
        points[24+2*i] = r + r * cos(angle)
        points[25+2*i] = r + r * sin(angle)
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
