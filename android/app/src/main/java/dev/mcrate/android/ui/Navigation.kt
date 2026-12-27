package dev.mcrate.android

import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.snap
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.detectHorizontalDragGestures
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.pager.PagerState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.lerp
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.layout
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import kotlin.math.*

internal val navHeight = 68.dp

/// Одна координата управляет страницей и маркером. При отпускании доводим до ближайшей вкладки.
@Composable
internal fun FloatingNav(pager: PagerState, navigate: (Tab) -> Unit) {
    val tabs = Tab.entries
    val go by rememberUpdatedState(navigate)
    var held by remember { mutableStateOf<Float?>(null) }
    val glass = LocalGlass.current
    val reduce = LocalReduceMotion.current
    val position = (held ?: (pager.currentPage + pager.currentPageOffsetFraction)).coerceIn(0f, tabs.lastIndex.toFloat())
    val grabbed by animateFloatAsState(if (held != null) 1f else 0f,
        if (reduce) snap() else MaterialTheme.motionScheme.fastSpatialSpec(), label = "Захват навигации")
    FloatingSurface(Modifier.widthIn(max = 352.dp).fillMaxWidth().height(navHeight), CircleShape) {
        BoxWithConstraints(Modifier.fillMaxSize().padding(6.dp).testTag("navbar").pointerInput(pager) {
            fun move(x: Float) {
                val value = (x / size.width * tabs.size - .5f).coerceIn(0f, tabs.lastIndex.toFloat())
                held = value
                val page = value.roundToInt()
                pager.requestScrollToPage(page, value - page)
            }
            detectHorizontalDragGestures(
                onDragStart = { move(it.x) },
                onHorizontalDrag = { change, _ -> change.consume(); move(change.position.x) },
                onDragCancel = { held = null; go(tabs[pager.currentPage]) },
                onDragEnd = { val page = held?.roundToInt() ?: pager.currentPage; held = null; go(tabs[page]) },
            )
        }) {
            val cell = maxWidth / tabs.size
            val stretch = if (reduce) 0f else sin(PI * (position % 1)).toFloat()
            val width = cell * (1f + .18f * stretch + grabbed * .04f)
            if (!glass) {
                Spacer(Modifier.offset(x = cell * position - (width - cell) / 2).width(width).fillMaxHeight()
                    .graphicsLayer { scaleY = 1f - .09f * stretch + .04f * grabbed }
                    .background(MaterialTheme.colorScheme.primary, RoundedCornerShape((28f - 8f * grabbed).dp)))
            }
            Row(Modifier.fillMaxSize().selectableGroup()) {
                tabs.forEach { tab ->
                    val active = position.roundToInt() == tab.ordinal
                    val input = remember { MutableInteractionSource() }
                    val progress = (1f - abs(position - tab.ordinal)).coerceIn(0f, 1f)
                    // rail.rs: в стекле цвет и насыщенность шрифта сменяются за 300 мс, без подложки.
                    val emphasis by animateFloatAsState(if (active) 1f else 0f,
                        if (!glass || reduce || held != null) snap() else tween(300), label = "Акцент навигации")
                    val pressed = pressProgress(input)
                    Box(Modifier.weight(1f).fillMaxHeight().clip(CircleShape)
                        .selectable(active, interactionSource = input, indication = null, role = Role.Tab) { navigate(tab) },
                        contentAlignment = Alignment.Center) {
                        NavItem(tab, if (glass) emphasis else progress, glass, pressed)
                    }
                }
            }
        }
    }
}

/// Подпись измеряется всегда: её прозрачность и положение иконки следуют за маркером.
@Composable
private fun NavItem(tab: Tab, progress: Float, glass: Boolean, pressed: State<Float>) {
    val colors = MaterialTheme.colorScheme
    val tint = lerp(colors.onSurfaceVariant, if (glass) colors.primary else colors.onPrimary, progress)
    val label = if (glass) 1f else progress
    Column(horizontalAlignment = Alignment.CenterHorizontally) {
        Icon(tab.icon, tab.title, Modifier.graphicsLayer {
            scaleX = .92f + .08f * progress - (if (glass) .12f * pressed.value else 0f)
            scaleY = scaleX
        }, tint = tint)
        Text(tab.title, modifier = Modifier.clearAndSetSemantics {}.layout { measurable, constraints ->
            val text = measurable.measure(constraints)
            layout(text.width, (text.height * label).roundToInt()) { text.place(0, 0) }
        }.graphicsLayer { alpha = label },
            color = tint, style = MaterialTheme.typography.labelMedium,
            fontWeight = androidx.compose.ui.text.font.lerp(if (glass) FontWeight.Normal else FontWeight.Medium, FontWeight.Bold, progress),
            maxLines = 1, overflow = TextOverflow.Ellipsis)
    }
}
