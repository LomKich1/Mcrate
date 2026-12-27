package dev.mcrate.android

import android.os.Build
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.interaction.*
import androidx.compose.foundation.layout.*
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.*
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.luminance
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import dev.mcrate.glass.Glass
import dev.mcrate.glass.GlassTrack
import kotlin.math.roundToInt

/// Геометрия paint_glass_slider и track_lens; ввод, клавиатура и доступность остаются у Slider.
@Composable
internal fun GlassTimeline(fraction: Float, enabled: Boolean, input: InteractionSource? = null) {
    val pressed = input?.collectIsPressedAsState()?.value == true
    val dragged = input?.collectIsDraggedAsState()?.value == true
    val focused = input?.collectIsFocusedAsState()?.value == true
    val hovered = input?.collectIsHoveredAsState()?.value == true
    val active = enabled && (pressed || dragged)
    val duration = if (LocalReduceMotion.current) 0 else 120
    val held by animateFloatAsState(if (active) 1f else 0f, tween(duration), label = "Захват")
    val grow by animateFloatAsState(if (active || hovered) 1f else 0f, tween(duration), label = "Ручка")
    val colors = MaterialTheme.colorScheme
    val right = colors.onSurface.copy(if (colors.surface.luminance() > .5f) 40f / 255f else 50f / 255f)
    val left = colors.primary.copy(alpha = if (enabled) 1f else .4f)
    val radius = (7.5f + 2f * grow).dp
    val width = radius * 2 + (6f + 13f * held).dp
    val height = radius * 2 + (4f * held).dp
    val thickness = (5f + 2f * grow).dp
    BoxWithConstraints(Modifier.fillMaxSize(), contentAlignment = Alignment.CenterStart) {
        val x = maxWidth * fraction
        Canvas(Modifier.fillMaxSize()) {
            val h = thickness.toPx()
            val start = Offset(0f, center.y - h / 2)
            drawRoundRect(right, start, Size(size.width, h), CornerRadius(h / 2))
            drawRoundRect(left, start, Size(x.toPx(), h), CornerRadius(h / 2))
            val lens = Size(width.toPx(), height.toPx())
            val pos = Offset(x.toPx(), center.y) - lens.center
            val round = CornerRadius(lens.height / 2)
            drawRoundRect(Color(0x2A000000), pos + Offset(0f, 1.3.dp.toPx()), lens, round)
            drawRoundRect(Color(0xF5FFFFFF), pos, lens, round)
            if (focused) drawRoundRect(left, pos - Offset(3.dp.toPx(), 3.dp.toPx()),
                Size(lens.width + 6.dp.toPx(), lens.height + 6.dp.toPx()), CornerRadius(round.x + 3.dp.toPx()),
                style = androidx.compose.ui.graphics.drawscope.Stroke(1.6.dp.toPx()))
        }
        if (held > .001f && Build.VERSION.SDK_INT >= 33 && liveGlass() && !LocalAppearance.current.quiet) {
            val base = glassMaterial(height / 2)
            val style = base.copy(edgeWidth = height * .34f, refraction = minOf(base.refraction * .25f, height * .32f),
                shadowRadius = 9.dp, shadowOffset = 3.dp, adaptiveContrast = 0f, tint = base.tint.copy(maxOf(base.tint.alpha, 95f / 255f)))
            val offset = with(LocalDensity.current) { (x - width / 2).toPx().roundToInt() }
            val rect = with(LocalDensity.current) {
                Rect(Offset(-offset.toFloat(), (height - thickness).toPx() / 2), Size(maxWidth.toPx(), thickness.toPx()))
            }
            Glass(Modifier.absoluteOffset { IntOffset(offset, 0) }.size(width, height), style, held, GlassTrack(rect, left, right))
        }
    }
}
