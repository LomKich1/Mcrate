package dev.mcrate.android

import androidx.compose.animation.core.*
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsHoveredAsState
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.layout.size
import androidx.compose.material3.IconButton
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.RoundRect
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.clipRect
import androidx.compose.ui.graphics.drawscope.withTransform
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.util.lerp
import kotlin.math.acos
import kotlin.math.roundToInt
import kotlin.math.tan
import kotlinx.coroutines.launch

/// Размеры в долях высоты паузы из play_pause.rs; после слияния у фигуры нет внутреннего шва.
private const val MorphMillis = 170
private const val MergedAt = .75f
private const val HalfGap = .09f
private const val PlayRounding = .13f
private const val PlayHeight = .36f

/// Кривая ПК без перелёта при смене состояния или перемотке по нажатию.
internal fun playerSmooth(t: Float) = t * t * (3f - 2f * t)

/// Квадратичная кривая Безье заменяет шесть отрезков egui. В вершине Play две точки совпадают.
private fun Path.rounded(vertices: List<Offset>, radius: Float) {
    val points = ArrayList<Offset>(vertices.size)
    for (point in vertices) {
        if (points.none { (it - point).getDistance() <= radius * .25f }) points.add(point)
    }
    for (i in points.indices) {
        val corner = points[i]
        val prev = points[(i + points.lastIndex) % points.size] - corner
        val next = points[(i + 1) % points.size] - corner
        val a = prev / prev.getDistance()
        val b = next / next.getDistance()
        val angle = acos((a.x * b.x + a.y * b.y).coerceIn(-1f, 1f)) * .5f
        val cut = minOf(radius / tan(angle).coerceAtLeast(.05f), prev.getDistance() / 2, next.getDistance() / 2)
        val start = corner + a * cut
        val end = corner + b * cut
        if (i == 0) moveTo(start.x, start.y) else lineTo(start.x, start.y)
        quadraticTo(corner.x, corner.y, end.x, end.y)
    }
    close()
}

private fun Path.playPause(p: Float) {
    rewind()
    val gap = HalfGap * (1f - p / MergedAt).coerceAtLeast(0f)
    val top = lerp(-.5f, -.4f, p)
    val outer = lerp(.39f, .545f, p)
    val bottom = lerp(.39f, 0f, p)
    if (p >= MergedAt) {
        rounded(listOf(Offset(-outer, top), Offset(outer, top), Offset(bottom, .5f), Offset(-bottom, .5f)), PlayRounding)
    } else {
        rounded(listOf(Offset(gap, top), Offset(outer, top), Offset(bottom, .5f), Offset(gap, .5f)), PlayRounding)
        rounded(listOf(Offset(-outer, top), Offset(-gap, top), Offset(-gap, .5f), Offset(-bottom, .5f)), PlayRounding)
    }
}

/// Плашки поворачиваются вместе с контуром, а не заменяются второй иконкой.
@Composable
internal fun PlayPauseIcon(active: Boolean, diameter: Dp) {
    val still = LocalReduceMotion.current
    val linear by animateFloatAsState(if (active) 0f else 1f,
        if (still) snap() else tween(MorphMillis, easing = LinearEasing), label = "Играть / пауза")
    val color = LocalContentColor.current
    val path = remember { Path() }
    Canvas(Modifier.size(diameter * PlayHeight), contentDescription = if (active) "Пауза" else "Играть") {
        val p = playerSmooth(linear)
        path.playPause(p)
        withTransform({
            translate(center.x, center.y)
            rotate(-90f * p, Offset.Zero)
            scale(size.height, size.height, Offset.Zero)
        }) { drawPath(path, color) }
    }
}

/// Контур листа округляется до пластинки в сетке стандартной иконки Material.
private const val TextIconSize = 24f
private const val RecordRadius = 9f
private val TextIconStroke = Stroke(width = 2f, cap = StrokeCap.Round)

/// Верхняя и нижняя строки смыкаются в кольцо, средняя сжимается до центра пластинки.
private fun Path.textToRecord(p: Float) {
    rewind()
    val radius = CornerRadius(lerp(3f, RecordRadius, p))
    addRoundRect(RoundRect(-RecordRadius, -RecordRadius, RecordRadius, RecordRadius, radius))
    val edge = lerp(4f, 0f, p)
    val bend = lerp(4f, 3.5f, p)
    val left = lerp(-5f, -3.5f, p)
    val right = -left
    moveTo(left, -edge)
    quadraticTo(left, -bend, 0f, -bend)
    quadraticTo(right, -bend, right, -edge)
    moveTo(left, edge)
    quadraticTo(left, bend, 0f, bend)
    quadraticTo(lerp(1f, right, p), bend, lerp(1f, right, p), edge)
    val middle = lerp(5f, 0f, p)
    moveTo(-middle, 0f)
    lineTo(middle, 0f)
}

@Composable
internal fun PlayerTextToggle(lyrics: Boolean, onClick: () -> Unit) {
    val target = if (lyrics) 1f else 0f
    val progress by animateFloatAsState(target, if (LocalReduceMotion.current) snap() else tween(MorphMillis),
        label = "Текст / обложка")
    val path = remember { Path() }
    PlainAction(if (lyrics) "Скрыть текст" else "Показать текст", onClick) {
        val color = if (lyrics) MaterialTheme.colorScheme.primary else LocalContentColor.current
        Canvas(Modifier.size(TextIconSize.dp)) {
            path.textToRecord(progress)
            val scale = size.minDimension / TextIconSize
            withTransform({ translate(center.x, center.y); scale(scale, scale, Offset.Zero) }) {
                drawPath(path, color, style = TextIconStroke)
            }
        }
    }
}

/// Сдвиг в пикселях исходного видео из skip.rs, масштаб и непрозрачность треугольника.
private const val VideoHeight = 63.4f
private const val VideoFps = 60f
private const val RestX = -.15f
private const val BarRight = .5f
private val SkipHeight = 20.dp
private data class SkipFrame(val shift: Float, val scale: Float, val alpha: Float = 1f)

private val outgoing = listOf(
    SkipFrame(0f, 1f), SkipFrame(.5f, 1f), SkipFrame(2.3f, .97f), SkipFrame(3.3f, .95f),
    SkipFrame(5f, .92f), SkipFrame(8.4f, .91f), SkipFrame(11.8f, .87f), SkipFrame(14.3f, .80f),
    SkipFrame(18.1f, .74f), SkipFrame(22.4f, .67f), SkipFrame(27f, .60f), SkipFrame(31.4f, .53f),
    SkipFrame(35.7f, .47f), SkipFrame(39f, .43f),
)
private val incoming = listOf(
    SkipFrame(-22.6f, .27f, 0f), SkipFrame(-22.6f, .27f, 0f), SkipFrame(-22.6f, .27f, 0f),
    SkipFrame(-22.6f, .27f, 0f), SkipFrame(-22.6f, .27f, .2f), SkipFrame(-21.6f, .32f, .4f),
    SkipFrame(-20.1f, .35f, .6f), SkipFrame(-18.1f, .41f, .8f), SkipFrame(-15.1f, .48f),
    SkipFrame(-12.1f, .585f), SkipFrame(-8.1f, .71f), SkipFrame(-4.1f, .83f), SkipFrame(.4f, .95f),
    SkipFrame(2.4f, 1.035f), SkipFrame(4.4f, 1.053f), SkipFrame(3.8f, 1.05f), SkipFrame(3.4f, 1.04f),
    SkipFrame(2.9f, 1.04f), SkipFrame(2.4f, 1.035f), SkipFrame(2.3f, 1.03f), SkipFrame(1.8f, 1f),
    SkipFrame(1.7f, 1f), SkipFrame(0f, 1f),
)

private fun List<SkipFrame>.sample(frame: Float): SkipFrame {
    val index = frame.toInt()
    val a = this[index]
    val b = this[minOf(index + 1, lastIndex)]
    val t = frame - index
    return SkipFrame(lerp(a.shift, b.shift, t), lerp(a.scale, b.scale, t), lerp(a.alpha, b.alpha, t))
}

private fun DrawScope.triangle(path: Path, frame: SkipFrame, color: Color) {
    withTransform({
        translate(RestX + frame.shift / VideoHeight, 0f)
        scale(frame.scale, frame.scale, Offset.Zero)
    }) { drawPath(path, color, alpha = frame.alpha) }
}

/// Полоска неподвижна. Зеркалируем весь рисунок вместе с отсечением уходящей фигуры.
@Composable
private fun SkipIcon(forward: Boolean, frame: Animatable<Float, AnimationVector1D>) {
    val color = LocalContentColor.current
    val bar = remember { Path().apply {
        rounded(listOf(Offset(.341f, -.5f), Offset(BarRight, -.5f), Offset(BarRight, .5f), Offset(.341f, .5f)), .097f)
    } }
    val triangle = remember { Path().apply {
        rounded(listOf(Offset(-.35f, -.558f), Offset(.424f, 0f), Offset(-.35f, .558f)), .129f)
    } }
    Canvas(Modifier.size(SkipHeight), contentDescription = if (forward) "Следующий трек" else "Предыдущий трек") {
        val time = frame.value
        withTransform({
            translate(center.x, center.y)
            scale(if (forward) size.height else -size.height, size.height, Offset.Zero)
        }) {
            drawPath(bar, color)
            if (time <= outgoing.lastIndex) {
                clipRect(-1f, -1f, BarRight, 1f) { triangle(triangle, outgoing.sample(time), color) }
            }
            triangle(triangle, incoming.sample(time), color)
        }
    }
}

/// Масштаб нажатия и пружина из press.rs. Размер зоны касания не меняется.
@Composable
internal fun playerButtonMotion(input: MutableInteractionSource, primary: Boolean = false): Modifier {
    if (LocalReduceMotion.current) return Modifier
    val pressed by input.collectIsPressedAsState()
    val hovered by input.collectIsHoveredAsState()
    val press by animateFloatAsState(if (pressed) .92f else 1f, spring(.6f, 800f), label = "Нажатие")
    val hover by animateFloatAsState(if (hovered) 1f else 0f, tween(160), label = "Наведение")
    return Modifier.graphicsLayer {
        scaleX = press * (if (primary) 1f + .10f * hover else .88f + .17f * hover)
        scaleY = scaleX
    }
}

/// Каждый клик, в том числе повторный до конца анимации, сразу передаётся Media3.
@Composable
internal fun SkipButton(forward: Boolean, enabled: Boolean, onClick: () -> Unit) {
    val still = LocalReduceMotion.current
    val end = incoming.lastIndex.toFloat()
    val frame = remember(still) { Animatable(end) }
    val scope = rememberCoroutineScope()
    val input = remember { MutableInteractionSource() }
    val motion = playerButtonMotion(input)
    IconButton(enabled = enabled, interactionSource = input, onClick = {
        if (!still) scope.launch {
            frame.snapTo(0f)
            frame.animateTo(end, tween((end * 1000f / VideoFps).roundToInt(), easing = LinearEasing))
        }
        onClick()
    }) {
        androidx.compose.foundation.layout.Box(motion) { SkipIcon(forward, frame) }
    }
}
