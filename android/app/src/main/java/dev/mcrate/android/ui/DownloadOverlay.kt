package dev.mcrate.android

import android.os.SystemClock
import androidx.compose.animation.core.CubicBezierEasing
import androidx.compose.animation.core.FastOutSlowInEasing
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.launch
import kotlin.math.PI
import kotlin.math.cos
import kotlin.math.sin

private const val DropMs = 620L
private const val FadeMs = 220L
private const val SpinDelayMs = 1000L
private val dropCurve = CubicBezierEasing(.05f, .7f, .1f, 1f)

internal data class DownloadVisual(val start: Long, val end: Long? = null)

/// Время относится к заданию, не к строке: при прокрутке падение стрелки не повторяется.
internal class DownloadVisuals(scope: CoroutineScope, busy: StateFlow<Set<String>>) {
    private val rows = mutableStateMapOf<String, DownloadVisual>()
    operator fun get(id: String) = rows[id]

    init {
        scope.launch {
            var previous = emptySet<String>()
            busy.collect { active ->
                val now = SystemClock.uptimeMillis()
                for (id in active - previous) rows[id] = DownloadVisual(now)
                for (id in previous - active) {
                    val finished = rows[id]?.copy(end = now) ?: continue
                    rows[id] = finished
                    launch {
                        delay(maxOf(finished.start + DropMs - now, 0L) + FadeMs)
                        if (rows[id] === finished) rows.remove(id)
                    }
                }
                previous = active
            }
        }
    }
}

@Composable
internal fun DownloadOverlay(id: String, visual: DownloadVisual, modifier: Modifier) {
    val reduced = LocalReduceMotion.current
    if (reduced && visual.end != null) return
    val elapsed = remember(visual.start) { mutableLongStateOf(SystemClock.uptimeMillis() - visual.start) }
    val finished = visual.end?.minus(visual.start)
    LaunchedEffect(visual, reduced) {
        if (reduced) return@LaunchedEffect
        val start = SystemClock.uptimeMillis() - visual.start
        val firstFrame = withFrameMillis { it }
        while (true) {
            elapsed.longValue = start + withFrameMillis { it - firstFrame }
            if (finished != null && elapsed.longValue >= maxOf(finished, DropMs) + FadeMs) break
            if (finished == null && elapsed.longValue in DropMs until SpinDelayMs) delay(SpinDelayMs - elapsed.longValue)
        }
    }
    val path = remember { Path() }
    Canvas(modifier.testTag("download:$id").semantics {
        if (finished == null) stateDescription = "Скачивается"
    }.graphicsLayer {
        alpha = if (finished == null) 1f else (1f - (elapsed.longValue - maxOf(finished, DropMs)).toFloat() / FadeMs).coerceIn(0f, 1f)
    }.clip(RoundedCornerShape(Metrics.gap)).background(Color.Black.copy(alpha = 150f / 255f))) {
        val ms = elapsed.longValue
        val drop = if (reduced) 1f else dropCurve.transform((ms.toFloat() / DropMs).coerceIn(0f, 1f))
        val since = if (reduced || (finished != null && finished <= SpinDelayMs)) 0f else (ms - SpinDelayMs).coerceAtLeast(0).toFloat()
        val morph = if (reduced) 1f else FastOutSlowInEasing.transform((since / 500f).coerceAtMost(1f))
        val turn = (if (since < 500f) since * since / 1000f else since - 250f) * (2 * PI / 1100).toFloat()
        val side = size.minDimension * .52f
        val width = side * .085f
        // Одна линия: две ножки и дно лотка постепенно сворачиваются в дугу 285°.
        path.reset()
        for (i in 0..62) {
            val u = i / 62f
            val trayX = (1.24f * u - .62f).coerceIn(-.34f, .34f)
            val trayY = minOf(.34f, .06f + 1.24f * minOf(u, 1f - u))
            val angle = (PI / 2 + 285 * PI / 180 * (.5f - u) + turn).toFloat()
            val x = center.x + side * (trayX * (1 - morph) + .56f * cos(angle) * morph)
            val y = center.y + side * (trayY * (1 - morph) + .56f * sin(angle) * morph)
            if (i == 0) path.moveTo(x, y) else path.lineTo(x, y)
        }
        drawPath(path, Color.White, style = Stroke(width, cap = StrokeCap.Round, join = StrokeJoin.Round))
        val fall = -.5f + drop * (.6f + drop * (.06f - .01f * drop))
        val tip = center + Offset(0f, side * (fall + .065f * morph))
        drawLine(Color.White, tip - Offset(0f, side * .43f), tip, width, StrokeCap.Round)
        val head = side * .2f
        drawLine(Color.White, tip - Offset(head, head), tip, width, StrokeCap.Round)
        drawLine(Color.White, tip - Offset(-head, head), tip, width, StrokeCap.Round)
    }
}
