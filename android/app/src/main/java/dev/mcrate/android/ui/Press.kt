package dev.mcrate.android

import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.spring
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.*
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.sizeIn
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.ripple
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import kotlinx.coroutines.Job
import kotlinx.coroutines.launch

/// Пружины PressSquish из ScheduleApp. Даже короткий тап успевает сжать карточку.
@Composable
internal fun pressProgress(source: InteractionSource): State<Float> {
    val enabled = !LocalReduceMotion.current
    val progress = remember(source, enabled) { Animatable(0f) }
    LaunchedEffect(source, enabled) {
        if (!enabled) return@LaunchedEffect
        var job: Job? = null
        source.interactions.collect { interaction ->
            when (interaction) {
                is PressInteraction.Press -> {
                    job?.cancel()
                    job = launch { progress.animateTo(1f, spring(.9f, 1400f)) }
                }
                is PressInteraction.Release, is PressInteraction.Cancel -> {
                    val press = job
                    job = launch {
                        if (interaction is PressInteraction.Cancel) press?.cancel() else press?.join()
                        progress.animateTo(0f, spring(.55f, 700f))
                    }
                }
            }
        }
    }
    return progress.asState()
}

internal fun Modifier.squish(progress: State<Float>) = graphicsLayer {
    scaleX = 1f - .04f * progress.value
    scaleY = scaleX
}

/// Как у Card из ScheduleApp: граница волны задаётся до clickable, а не после него.
@Composable
internal fun Modifier.pressAction(
    label: String? = null,
    shape: Shape = RoundedCornerShape(Metrics.gutter),
    action: () -> Unit,
): Modifier {
    val source = remember { MutableInteractionSource() }
    return squish(pressProgress(source)).clip(shape).clickable(
        interactionSource = source, indication = pressRipple(), onClickLabel = label, onClick = action,
    )
}

/// Стандартная волна Material 3 с системным эффектом нажатия.
@Composable
internal fun pressRipple() = if (LocalReduceMotion.current) null else ripple(bounded = true)

/// Иконка без подложки: подпись и доступная область касания принадлежат самой кнопке.
@Composable
internal fun PlainAction(
    label: String,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    enabled: Boolean = true,
    content: @Composable () -> Unit,
) {
    val source = remember { MutableInteractionSource() }
    Box(modifier.sizeIn(minWidth = Metrics.touch, minHeight = Metrics.touch)
        .semantics { contentDescription = label }
        .clickable(interactionSource = source, indication = null, enabled = enabled, role = Role.Button, onClick = onClick),
        contentAlignment = Alignment.Center) {
        Box(Modifier.squish(pressProgress(source))) { content() }
    }
}
