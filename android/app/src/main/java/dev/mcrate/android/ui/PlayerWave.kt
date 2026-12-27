package dev.mcrate.android

import androidx.compose.animation.core.*
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.interaction.*
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.*
import androidx.compose.ui.graphics.*
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.unit.dp
import kotlin.math.PI
import kotlin.math.ceil
import kotlin.math.exp
import kotlin.math.sin

/// Размеры wavy_bar.rs в независимых от плотности единицах, скорость в dp/с.
private val TrackWidth = 4.dp
private val Amplitude = 3.dp
private val Wavelength = 40.dp
private val HandleHeight = 18.dp
private val HandleGap = 2.5.dp
private val PointStep = 1.5.dp
private const val WaveSpeed = 23.7
private const val EndFade = .1f
private const val Tau = 2 * PI
private const val FlattenSeconds = .1f
private const val Settled = .002f

/// Время кадра читается только в фазе отрисовки. У неподвижной дорожки нет кадрового цикла.
@Composable
private fun waveMotion(waving: Boolean, still: Boolean): State<Offset> {
    val target = if (waving) 1f else 0f
    // В x хранится доля амплитуды, в y — фаза. Обновляются одним снимком.
    return produceState(Offset(target, 0f), waving, still) {
        if (still) {
            value = Offset(target, 0f)
            return@produceState
        }
        var last = 0L
        while (waving || value.x > 0f) {
            withFrameNanos { now ->
                val dt = if (last == 0L) 0f else ((now - last) / 1e9f).coerceAtMost(.05f)
                last = now
                val strength = target + (value.x - target) * exp(-dt / FlattenSeconds)
                val phase = (now / 1e9 * WaveSpeed / Wavelength.value % 1.0) * Tau
                value = Offset(if (kotlin.math.abs(target - strength) < Settled) target else strength, phase.toFloat())
            }
        }
    }
}

private fun DrawScope.drawWave(path: Path, end: Float, motion: Offset, color: Color) {
    val radius = TrackWidth.toPx() / 2
    val span = end - 2 * radius
    if (span <= 0f) return
    val count = ceil(span / PointStep.toPx()).toInt().coerceAtLeast(1)
    val scale = Tau / Wavelength.toPx()
    val height = Amplitude.toPx() * motion.x
    path.rewind()
    for (i in 0..count) {
        val x = radius + span * i / count
        val y = center.y + height * sin(x * scale + motion.y).toFloat()
        if (i == 0) path.moveTo(x, y) else path.lineTo(x, y)
    }
    drawPath(path, color, style = Stroke(radius * 2, cap = StrokeCap.Round, join = StrokeJoin.Round))
}

/// Пройденная часть затихает на последних 10 % трека, на паузе и под пальцем.
@Composable
internal fun PlayerWave(fraction: Float, playing: Boolean, enabled: Boolean, input: InteractionSource? = null) {
    val pressed = input?.collectIsPressedAsState()?.value == true || input?.collectIsDraggedAsState()?.value == true
    val hovered = input?.collectIsHoveredAsState()?.value == true
    val focused = input?.collectIsFocusedAsState()?.value == true
    val still = LocalReduceMotion.current
    val fade = playerSmooth(((1f - fraction) / EndFade).coerceIn(0f, 1f))
    val motion by waveMotion(playing && !pressed && fade > 0f && fraction > 0f, still)
    val width by animateDpAsState(when {
        enabled && pressed -> 2.dp
        enabled && hovered -> 8.dp
        else -> 4.dp
    }, if (still) snap() else tween(120), label = "Ширина ручки")
    val colors = MaterialTheme.colorScheme
    val foreground = if (enabled) colors.primary else colors.onSurfaceVariant.copy(120f / 255f)
    val path = remember { Path() }
    Canvas(Modifier.fillMaxSize()) {
        val x = size.width * fraction
        val gap = width.toPx() / 2 + HandleGap.toPx()
        val right = x + gap
        val h = TrackWidth.toPx()
        drawWave(path, x - gap, Offset(motion.x * fade, motion.y), foreground)
        if (right < size.width) drawRoundRect(colors.onSurface.copy(if (colors.surface.luminance() > .5f) 40f / 255f else 50f / 255f),
            Offset(right, center.y - h / 2), Size(size.width - right, h), CornerRadius(h / 2))
        val handle = Size(width.toPx(), HandleHeight.toPx())
        val pos = Offset(x, center.y) - handle.center
        drawRoundRect(foreground, pos, handle, CornerRadius(handle.width / 2))
        if (focused) drawRoundRect(colors.primary, pos - Offset(3.dp.toPx(), 3.dp.toPx()),
            Size(handle.width + 6.dp.toPx(), handle.height + 6.dp.toPx()), CornerRadius(4.dp.toPx()),
            style = Stroke(2.dp.toPx()))
    }
}
