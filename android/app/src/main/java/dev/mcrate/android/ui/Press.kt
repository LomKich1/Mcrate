package dev.mcrate.android

import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.spring
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.*
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.graphicsLayer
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

@Composable
internal fun Modifier.pressAction(label: String? = null, action: () -> Unit): Modifier {
    val source = remember { MutableInteractionSource() }
    return squish(pressProgress(source)).clickable(interactionSource = source, onClickLabel = label, onClick = action)
}
