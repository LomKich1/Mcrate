package dev.mcrate.android

import android.graphics.Canvas
import android.graphics.Paint
import androidx.compose.animation.core.*
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.*
import androidx.compose.ui.graphics.layer.drawLayer
import androidx.compose.ui.layout.layout
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.layout.positionInRoot
import androidx.compose.ui.platform.testTag
import kotlinx.coroutines.*
import kotlinx.coroutines.flow.first
import androidx.compose.ui.draw.clipToBounds
import kotlin.math.*
import kotlin.random.Random

internal val likeRevealEasing = CubicBezierEasing(.05f, .7f, .1f, 1f)

// Список воспроизведения меняется сразу. Только представление удерживает удалённую строку.
internal class LikeMotion(initial: List<Song>) {
    var rows by mutableStateOf(initial)
        private set
    val fraction = Animatable(1f)
    var entering by mutableStateOf(emptySet<String>())
    var leaving by mutableStateOf<String?>(null)
    var dust by mutableStateOf<LikeDust?>(null)
    val visible = mutableSetOf<String>()
    private var previous = initial

    suspend fun update(next: List<Song>) {
        val old = previous
        if (old === next) return
        previous = next
        val before = old.mapTo(hashSetOf()) { it.id }
        val after = next.mapTo(hashSetOf()) { it.id }
        val removed = before - after
        val added = after - before
        val gone = removed.singleOrNull()?.takeIf { it in visible && added.isEmpty() }
        try {
            when {
                gone != null -> {
                    rows = old
                    leaving = gone
                    fraction.snapTo(1f)
                    // Снимок готовит только видимая строка. Не зависаем при уходе за край экрана.
                    withTimeoutOrNull(350) { snapshotFlow { dust }.first { it != null } }
                    coroutineScope {
                        dust?.let { launch { it.time.animateTo(.94f, tween(940, easing = LinearEasing)) } }
                        fraction.animateTo(0f, tween(300, easing = FastOutSlowInEasing))
                        rows = next
                    }
                }
                added.size in 1..3 && removed.isEmpty() -> {
                    fraction.snapTo(0f)
                    entering = added
                    rows = next
                    fraction.animateTo(1f, tween(420, easing = likeRevealEasing))
                }
            }
        } finally {
            rows = next
            entering = emptySet()
            leaving = null
            dust = null
        }
    }
}

@Composable
internal fun rememberLikeMotion(songs: List<Song>): LikeMotion? {
    if (LocalReduceMotion.current) return null
    val motion = remember { LikeMotion(songs) }
    LaunchedEffect(songs) { motion.update(songs) }
    return motion
}

@Composable
internal fun LikeMotion.rowModifier(id: String): Modifier {
    DisposableEffect(id) {
        visible.add(id)
        onDispose { visible.remove(id) }
    }
    val remove = leaving == id
    if (!remove && id !in entering) return Modifier
    val resize = Modifier.layout { measurable, constraints ->
        val row = measurable.measure(constraints)
        layout(row.width, (row.height * fraction.value).roundToInt()) { row.place(0, 0) }
    }
    if (!remove) return Modifier.clipToBounds().then(resize).graphicsLayer { alpha = fraction.value }
    if (dust != null) return resize.graphicsLayer { alpha = 0f }
    val layer = rememberGraphicsLayer()
    val recorded = remember { CompletableDeferred<Unit>() }
    var origin by remember { mutableStateOf(Offset.Zero) }
    LaunchedEffect(id) {
        recorded.await()
        try {
            val image = layer.toImageBitmap()
            val particles = withContext(Dispatchers.Default) { LikeDust(image, id.hashCode()) }
            particles.origin = origin
            if (!fraction.isRunning && fraction.value == 1f) dust = particles
        } catch (e: CancellationException) { throw e }
        catch (_: Exception) { /* Если снимок недоступен, остаётся схлопывание. */ }
    }
    return resize.onGloballyPositioned { origin = it.positionInRoot() }.drawWithContent {
        if (!recorded.isCompleted) {
            layer.record { this@drawWithContent.drawContent() }
            recorded.complete(Unit)
        }
        if (dust == null) {
            layer.alpha = fraction.value
            drawLayer(layer)
        }
    }
}

@Composable
internal fun LikeParticles(dust: LikeDust) {
    var origin by remember { mutableStateOf(Offset.Zero) }
    Canvas(Modifier.fillMaxSize().testTag("likeDust").onGloballyPositioned { origin = it.positionInRoot() }) {
        val offset = dust.origin - origin
        val canvas = drawContext.canvas.nativeCanvas
        canvas.save()
        canvas.translate(offset.x, offset.y)
        dust.draw(canvas, density)
        canvas.restore()
    }
}

// Физика из thanos.wgsl. На телефоне ограничиваем число ячеек и рисуем точки
// одного цвета одним вызовом, без выделения объектов для каждой частицы в кадре.
internal class LikeDust(image: ImageBitmap, seed: Int) {
    var origin = Offset.Zero
    val time = Animatable(0f)
    private val paint = Paint()
    private val step = ceil(sqrt(image.width * image.height / 14000f)).toInt().coerceAtLeast(1)
    private class Particle(val x: Float, val y: Float, val vx: Float, val vy: Float, val delay: Float)
    private val groups = mutableMapOf<Int, MutableList<Particle>>()
    private val points: FloatArray

    init {
        val pixels = IntArray(image.width * image.height)
        image.readPixels(pixels)
        val random = Random(seed)
        for (y in step / 2 until image.height step step) for (x in step / 2 until image.width step step) {
            val color = pixels[y * image.width + x]
            if (color ushr 24 < 32) continue
            val u = x.toFloat() / image.width
            val tint = color and 0xfff0f0f0.toInt() or 0x080808
            groups.getOrPut(tint) { mutableListOf() }.add(Particle(x.toFloat(), y.toFloat(),
                (u - .5f) * 175f + (random.nextFloat() - .5f) * 95f, -18f - random.nextFloat() * 92f,
                u * .12f + random.nextFloat() * .035f))
        }
        points = FloatArray((groups.values.maxOfOrNull { it.size } ?: 0) * 2)
    }

    fun draw(canvas: Canvas, density: Float) {
        val elapsed = time.value
        val fade = (1f - (elapsed - .077f).coerceAtLeast(0f) / .78f).coerceAtLeast(0f).pow(1.25f)
        paint.strokeWidth = step * (.58f + .42f * fade)
        for ((color, particles) in groups) {
            var count = 0
            for (p in particles) {
                val age = (elapsed - p.delay).coerceAtLeast(0f)
                if (age >= .78f) continue
                points[count++] = p.x + p.vx * age * density
                points[count++] = p.y + (p.vy + 9f * age) * age * density
            }
            paint.color = color
            paint.alpha = (paint.alpha * fade).roundToInt()
            if (count > 0) canvas.drawPoints(points, 0, count, paint)
        }
    }
}
