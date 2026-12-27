package dev.mcrate.android

import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.snap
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
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.Role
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
            val marker = if (glass) MaterialTheme.colorScheme.onSurface.copy(.14f) else MaterialTheme.colorScheme.primary
            Spacer(Modifier.offset(x = cell * position - (width - cell) / 2).width(width).fillMaxHeight()
                .graphicsLayer { scaleY = 1f - .09f * stretch + .04f * grabbed }
                .background(marker, RoundedCornerShape((28f - 8f * grabbed).dp)))
            Row(Modifier.fillMaxSize().selectableGroup()) {
                tabs.forEach { tab ->
                    val active = position.roundToInt() == tab.ordinal
                    val input = remember { MutableInteractionSource() }
                    val progress = (1f - abs(position - tab.ordinal)).coerceIn(0f, 1f)
                    Box(Modifier.weight(1f).fillMaxHeight().squish(pressProgress(input)).clip(CircleShape)
                        .selectable(active, interactionSource = input, role = Role.Tab) { navigate(tab) },
                        contentAlignment = Alignment.Center) { NavItem(tab, active, progress, glass) }
                }
            }
        }
    }
}

@Composable
private fun NavItem(tab: Tab, active: Boolean, progress: Float, glass: Boolean) {
    val colors = MaterialTheme.colorScheme
    val target = if (!active) colors.onSurfaceVariant else if (glass) colors.primary else colors.onPrimary
    val tint by animateColorAsState(target, if (LocalReduceMotion.current) snap() else MaterialTheme.motionScheme.fastEffectsSpec(),
        label = "Активная вкладка")
    Column(horizontalAlignment = Alignment.CenterHorizontally) {
        Icon(tab.icon, if (active) null else tab.title, Modifier.graphicsLayer {
            scaleX = .92f + .08f * progress
            scaleY = scaleX
        }, tint = tint)
        if (glass || active) Text(tab.title, color = tint, style = MaterialTheme.typography.labelMedium,
            fontWeight = if (active) FontWeight.Bold else FontWeight.Medium, maxLines = 1, overflow = TextOverflow.Ellipsis)
    }
}
