package dev.mcrate.android

import androidx.compose.animation.*
import androidx.compose.animation.core.*
import androidx.compose.foundation.*
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.ArrowDropDown
import androidx.compose.material.icons.rounded.Check
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.layout.boundsInWindow
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalWindowInfo
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.*
import androidx.compose.ui.window.Popup
import androidx.compose.ui.window.PopupProperties

private val corner = 24.dp

@Composable
internal fun ThemeMenu(a: Appearance, change: (Appearance) -> Unit) {
    val state = remember { MutableTransitionState(false) }
    val open = state.targetState
    val still = LocalReduceMotion.current
    val radius by animateDpAsState(if (open) 0.dp else corner, if (still) snap() else tween(200))
    val angle by animateFloatAsState(if (open) 180f else 0f, if (still) snap() else tween(250))
    val density = LocalDensity.current
    val height = LocalWindowInfo.current.containerSize.height
    val bottom = WindowInsets.safeDrawing.getBottom(density)
    val top = WindowInsets.safeDrawing.getTop(density)
    var size by remember { mutableStateOf(IntSize.Zero) }
    var above by remember { mutableStateOf(false) }
    var limit by remember { mutableStateOf(288.dp) }
    Column {
        SectionTitle("Цветовая тема")
        Box(Modifier.fillMaxWidth().onGloballyPositioned {
            val bounds = it.boundsInWindow()
            size = it.size
            val below = height - bottom - bounds.bottom
            val available = bounds.top - top
            above = below < with(density) { 192.dp.toPx() } && available > below
            limit = with(density) { (if (above) available else below).toDp().coerceIn(48.dp, 288.dp) }
        }) {
            val start = if (above) radius else corner
            val end = if (above) corner else radius
            FilledTonalButton(onClick = { state.targetState = !open },
                modifier = Modifier.fillMaxWidth().heightIn(min = 48.dp),
                shape = RoundedCornerShape(start, start, end, end)) {
                Swatch(a.palette, a.accent)
                Text(a.palette.title, Modifier.weight(1f))
                Icon(Icons.Rounded.ArrowDropDown, if (open) "Свернуть список тем" else "Выбрать тему", Modifier.rotate(angle))
            }
            if (state.currentState || open) {
                Popup(alignment = if (above) Alignment.BottomStart else Alignment.TopStart,
                    offset = IntOffset(0, if (above) -size.height else size.height),
                    onDismissRequest = { state.targetState = false }, properties = PopupProperties(focusable = true)) {
                    ThemeList(a, state, above, with(density) { size.width.toDp() }, limit) {
                        state.targetState = false
                        change(a.copy(palette = it))
                    }
                }
            }
        }
    }
    if (a.palette == Palette.Custom) CustomAccent(a, change)
}

@Composable
private fun ThemeList(a: Appearance, state: MutableTransitionState<Boolean>, above: Boolean, width: Dp, limit: Dp, select: (Palette) -> Unit) {
    val anchor = if (above) Alignment.Bottom else Alignment.Top
    val still = LocalReduceMotion.current
    val scheme = MaterialTheme.colorScheme
    val edge = if (above) corner else 0.dp
    val other = if (above) 0.dp else corner
    AnimatedVisibility(visibleState = state,
        enter = if (still) EnterTransition.None else fadeIn(tween(120)) + expandVertically(tween(220), anchor),
        exit = if (still) ExitTransition.None else fadeOut(tween(120)) + shrinkVertically(tween(180), anchor)) {
        Surface(Modifier.width(width), shape = RoundedCornerShape(edge, edge, other, other),
            color = scheme.secondaryContainer, contentColor = scheme.onSecondaryContainer) {
            val offset = with(LocalDensity.current) { (48.dp * (a.palette.ordinal - 1).coerceAtLeast(0)).roundToPx() }
            Column(Modifier.heightIn(max = limit).verticalScroll(rememberScrollState(offset))) {
                Palette.entries.forEach { preset ->
                    val chosen = preset == a.palette
                    Row(Modifier.fillMaxWidth().background(if (chosen) scheme.onSecondaryContainer.copy(.1f) else Color.Transparent)
                        .selectable(chosen, role = Role.RadioButton) { select(preset) }
                        .heightIn(min = 48.dp).padding(horizontal = 20.dp), verticalAlignment = Alignment.CenterVertically) {
                        Swatch(preset, a.accent)
                        Text(preset.title, Modifier.weight(1f), style = MaterialTheme.typography.bodyLarge)
                        if (chosen) Icon(Icons.Rounded.Check, "Выбрано", Modifier.size(20.dp))
                    }
                }
            }
        }
    }
}

@Composable
private fun Swatch(preset: Palette, accent: Int) {
    val rgb = if (preset == Palette.Custom) accent else preset.sample
    Box(Modifier.size(20.dp).background(Color(rgb or 0xFF000000.toInt()), CircleShape)
        .border(1.dp, LocalContentColor.current.copy(.28f), CircleShape))
    Spacer(Modifier.width(12.dp))
}

@Composable
private fun CustomAccent(a: Appearance, change: (Appearance) -> Unit) {
    Choices("Основа", listOf("Светлая", "Тёмная"), if (a.customDark) 1 else 0) { change(a.copy(customDark = it == 1)) }
    var hex by remember { mutableStateOf("%06X".format(a.accent)) }
    Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState())) {
        for (rgb in listOf(0xE9312F, 0xEF8A28, 0xF8C945, 0x58C579, 0x18BDBD, 0x4F7CFF, 0x945FEA, 0xEF69AC)) {
            Box(Modifier.size(48.dp).semantics { contentDescription = "Цвет #%06X".format(rgb) }
                .selectable(a.accent == rgb, role = Role.RadioButton) {
                hex = "%06X".format(rgb)
                change(a.copy(accent = rgb))
            }, contentAlignment = Alignment.Center) {
                val border = if (a.accent == rgb) MaterialTheme.colorScheme.onSurface else Color.Transparent
                Box(Modifier.size(38.dp).border(3.dp, border, CircleShape)
                    .padding(5.dp).background(Color(rgb or 0xFF000000.toInt()), CircleShape))
            }
        }
    }
    OutlinedTextField(hex, { value ->
        hex = value.removePrefix("#").filter { it.isDigit() || it.lowercaseChar() in 'a'..'f' }.take(6).uppercase()
        if (hex.length == 6) hex.toIntOrNull(16)?.let { change(a.copy(accent = it)) }
    }, modifier = Modifier.fillMaxWidth(), prefix = { Text("#") }, label = { Text("Цвет HEX") }, singleLine = true,
        trailingIcon = { Swatch(Palette.Custom, a.accent) })
}
