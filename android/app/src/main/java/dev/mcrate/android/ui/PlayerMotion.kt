package dev.mcrate.android

import androidx.compose.animation.core.*
import androidx.compose.foundation.gestures.*
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.input.nestedscroll.*
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.unit.Velocity
import androidx.compose.ui.unit.dp

/// Жест и программный переход используют одну координату. Мини-плеер остаётся над
/// открывающимся экраном, пока не закончится затухание, и не растягивает содержимое.
@Stable
internal class PlayerMotion(open: Boolean, private val travel: Float, private val onOpen: (Boolean) -> Unit) {
    var anchor by mutableFloatStateOf(travel)
    val sheetTop get() = anchor * (1f - progress)
    val miniAlpha get() = 1f - playerSmooth(((progress - .06f) / .42f).coerceIn(0f, 1f))
    val sheetAlpha get() = playerSmooth((progress / .56f).coerceIn(0f, 1f))
    val contentAlpha get() = playerSmooth(((progress - .34f) / .38f).coerceIn(0f, 1f))
    private val position = Animatable(if (open) 1f else 0f).apply { updateBounds(0f, 1f) }
    private var releaseVelocity = 0f
    private var touch by mutableStateOf<Float?>(null)
    private var target by mutableStateOf(open)
    val progress get() = touch ?: position.value.coerceIn(0f, 1f)
    val dragging get() = touch != null

    fun pull(dy: Float) {
        touch = (progress - dy / anchor.coerceAtLeast(1f)).coerceIn(0f, 1f)
    }

    fun release(velocity: Float) {
        if (!dragging) return
        val next = when {
            velocity < -travel * 2 -> true
            velocity > travel * 2 -> false
            target -> (1f - progress) * anchor < travel * .33f
            else -> progress * anchor >= travel * .33f
        }
        // Жест измеряется в px/с вниз, а пружина — в долях полного хода вверх за секунду.
        releaseVelocity = -velocity / anchor.coerceAtLeast(1f)
        target = next
        onOpen(next)
        // Отпускание запускает settle даже при возврате на исходную страницу.
        revision++
    }

    var revision by mutableIntStateOf(0)
        private set

    suspend fun settle(open: Boolean, reduced: Boolean) {
        target = open
        val end = if (open) 1f else 0f
        val velocity = releaseVelocity
        releaseVelocity = 0f
        position.snapTo(progress)
        touch = null
        if (reduced || position.value == end) position.snapTo(end)
        else position.animateTo(end, spring(1f, 235f, .001f), initialVelocity = velocity)
    }

    /// Когда длинный текст или страница уже у верхнего края, отдаём остаток жеста плееру.
    val scroll = object : NestedScrollConnection {
        override fun onPreScroll(available: Offset, source: NestedScrollSource): Offset {
            if (!dragging || source != NestedScrollSource.UserInput) return Offset.Zero
            pull(available.y)
            return Offset(0f, available.y)
        }
        override fun onPostScroll(consumed: Offset, available: Offset, source: NestedScrollSource): Offset {
            if (source != NestedScrollSource.UserInput || available.y <= 0) return Offset.Zero
            pull(available.y)
            return Offset(0f, available.y)
        }
        override suspend fun onPreFling(available: Velocity): Velocity {
            if (!dragging) return Velocity.Zero
            release(available.y)
            return Velocity(0f, available.y)
        }
    }
}

@Composable
internal fun rememberPlayerMotion(open: Boolean, change: (Boolean) -> Unit): PlayerMotion {
    val travel = with(LocalDensity.current) { 240.dp.toPx() }
    val latest by rememberUpdatedState(change)
    val motion = remember(travel) { PlayerMotion(open, travel) { latest(it) } }
    val reduced = LocalReduceMotion.current
    LaunchedEffect(open, motion, reduced, motion.revision) { motion.settle(open, reduced) }
    return motion
}

@Composable
internal fun Modifier.pullPlayer(motion: PlayerMotion) = draggable(
    state = rememberDraggableState { motion.pull(it) }, orientation = Orientation.Vertical,
    onDragStopped = { motion.release(it) },
)
