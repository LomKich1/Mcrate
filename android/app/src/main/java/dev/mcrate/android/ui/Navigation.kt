package dev.mcrate.android

import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.snap
import androidx.compose.animation.core.tween
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.ui.graphics.Color
import dev.mcrate.glass.tabLens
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
    val inputs = remember { tabs.map { MutableInteractionSource() } }
    val pressed = inputs.map { it.collectIsPressedAsState().value }.any { it }
    val lens = android.os.Build.VERSION.SDK_INT >= 33 && liveGlass()
    val raised = held != null || (lens && (pressed || pager.isScrollInProgress))
    val grabbed by animateFloatAsState(if (raised && !reduce) 1f else 0f,
        if (reduce) snap() else MaterialTheme.motionScheme.fastSpatialSpec(), label = "Захват навигации")
    FloatingSurface(Modifier.widthIn(max = 352.dp).fillMaxWidth().height(navHeight), CircleShape, clipContent = !lens) {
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
            val colors = MaterialTheme.colorScheme
            val optics = if (android.os.Build.VERSION.SDK_INT >= 33 && lens) {
                val light = LocalAppearance.current.light
                val accent = when (LocalAppearance.current.palette) {
                    Palette.Light -> Color(0xFF0063BF)
                    Palette.Dark -> Color(0xFF23AAFF)
                    else -> colors.primary
                }
                Modifier.tabLens(position, tabs.size, grabbed.coerceIn(0f, 1f), colors.onSurface, accent,
                    if (light) Color.White.copy(.72f) else Color.Black.copy(.60f))
            } else Modifier
            Row(Modifier.fillMaxSize().selectableGroup().then(optics)) {
                tabs.forEach { tab ->
                    val active = position.roundToInt() == tab.ordinal
                    val input = inputs[tab.ordinal]
                    val progress = (1f - abs(position - tab.ordinal)).coerceIn(0f, 1f)
                    // rail.rs: в стекле цвет и насыщенность шрифта сменяются за 300 мс, без подложки.
                    val emphasis by animateFloatAsState(if (active) 1f else 0f,
                        if (!glass || reduce || held != null) snap() else tween(300), label = "Акцент навигации")
                    Box(Modifier.weight(1f).fillMaxHeight().clip(CircleShape)
                        .selectable(active, interactionSource = input, indication = null, role = Role.Tab) { navigate(tab) },
                        contentAlignment = Alignment.Center) {
                        NavItem(tab, if (glass && !lens) emphasis else progress, glass, lens)
                    }
                }
            }
        }
    }
}

/// Подпись измеряется всегда: её прозрачность и положение иконки следуют за маркером.
@Composable
private fun NavItem(tab: Tab, progress: Float, glass: Boolean, lens: Boolean) {
    val colors = MaterialTheme.colorScheme
    val tint = if (lens) Color.White else lerp(colors.onSurfaceVariant, if (glass) colors.primary else colors.onPrimary, progress)
    val label = if (glass) 1f else progress
    Column(horizontalAlignment = Alignment.CenterHorizontally) {
        Icon(tab.icon, tab.title, Modifier.graphicsLayer {
            scaleX = if (lens) 1f else .92f + .08f * progress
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
