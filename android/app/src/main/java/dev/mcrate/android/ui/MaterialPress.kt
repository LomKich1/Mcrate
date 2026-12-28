package dev.mcrate.android

import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.RowScope
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier

/// Один источник для вжатия и штатной волны Material, без второго обработчика нажатия.
@Composable
internal fun MaterialPress(
    modifier: Modifier = Modifier,
    content: @Composable (Modifier, MutableInteractionSource) -> Unit,
) {
    val source = remember { MutableInteractionSource() }
    val reduced = LocalReduceMotion.current
    val ripple = if (reduced) null else LocalRippleConfiguration.current
    val pressed = if (reduced) modifier else modifier.squish(pressProgress(source))
    CompositionLocalProvider(LocalRippleConfiguration provides ripple) { content(pressed, source) }
}

@Composable
internal fun PressButton(onClick: () -> Unit, modifier: Modifier = Modifier, enabled: Boolean = true,
    content: @Composable RowScope.() -> Unit) {
    MaterialPress(modifier) { pressed, source ->
        Button(onClick, modifier = pressed, enabled = enabled, interactionSource = source, content = content)
    }
}

@Composable
internal fun PressTonalButton(onClick: () -> Unit, modifier: Modifier, content: @Composable RowScope.() -> Unit) {
    MaterialPress(modifier) { pressed, source ->
        FilledTonalButton(onClick, modifier = pressed, interactionSource = source, content = content)
    }
}

@Composable
internal fun PressTextButton(onClick: () -> Unit, enabled: Boolean = true, content: @Composable RowScope.() -> Unit) {
    MaterialPress { pressed, source ->
        TextButton(onClick, modifier = pressed, enabled = enabled, interactionSource = source, content = content)
    }
}

@Composable
internal fun PressIconButton(onClick: () -> Unit, enabled: Boolean = true, content: @Composable () -> Unit) {
    MaterialPress { pressed, source ->
        IconButton(onClick, modifier = pressed, enabled = enabled, interactionSource = source, content = content)
    }
}

@Composable
internal fun PressMenuItem(label: String, onClick: () -> Unit) {
    MaterialPress { pressed, source ->
        DropdownMenuItem(text = { Text(label) }, onClick = onClick, modifier = pressed, interactionSource = source)
    }
}
