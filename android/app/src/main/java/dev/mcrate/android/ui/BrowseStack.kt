package dev.mcrate.android

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.pager.PagerState
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp

internal sealed interface Destination {
    val title: String
    data class Category(val kind: CollectionKind) : Destination { override val title = kind.title }
    data class Selection(val mix: Mix) : Destination { override val title = mix.title }
    enum class Feed(override val title: String) : Destination {
        Daily("Дневной дроп"), Weekly("Недельный дроп"),
    }
}

/// Каждый уровень оставляет на месте свою страницу и её позицию прокрутки.
@Composable
internal fun BrowseStack(
    music: Music, add: () -> Unit, settings: () -> Unit, pager: PagerState, bottom: Dp,
    backEnabled: Boolean, route: Destination? = null, back: (() -> Unit)? = null,
    dock: @Composable BoxScope.(Boolean) -> Unit,
    root: @Composable (PageActions, PaddingValues) -> Unit,
) {
    val focus = LocalFocusManager.current
    SettingsPush<Destination>(parallax = false, backEnabled = backEnabled, underlay = { push ->
        val actions = PageActions(add, settings) { next ->
            focus.clearFocus()
            if (next != route) push(next)
        }
        val tab = Tab.entries[pager.currentPage]
        val brand = route == null && tab == Tab.Home
        val title = route?.title ?: if (brand) "Mcrate" else tab.title
        val top = WindowInsets.safeDrawing.asPaddingValues().calculateTopPadding() + Metrics.touch + Metrics.gap * 2
        val padding = PaddingValues(top = top, bottom = if (route == null) bottom else (bottom - navHeight).coerceAtLeast(Metrics.gutter))
        Backdrop(content = {
            val openDetail: (Detail?) -> Unit = { if (it != null) actions.open(it) else back?.invoke() }
            CompositionLocalProvider(LocalDetail provides openDetail) {
                Box(Modifier.fillMaxSize().windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Horizontal + WindowInsetsSides.Bottom)),
                    contentAlignment = Alignment.TopCenter) {
                    Box(Modifier.widthIn(max = Metrics.pageWidth).fillMaxSize()) {
                        when (route) {
                            null -> root(actions, padding)
                            is Destination.Category -> CollectionPage(music, rememberLazyListState(), padding, actions, route.kind)
                            is Detail -> DetailPage(music, route, padding)
                            is CloudPage -> CloudLibrary(music, route, padding, actions.open, back)
                            else -> DiscoveryPage(music, route, padding)
                        }
                    }
                }
            }
        }) {
            PageEdge(top + 24.dp)
            val background = if (LocalGlass.current) Modifier else Modifier.background(MaterialTheme.colorScheme.surface)
            Box(Modifier.fillMaxWidth().height(top).then(background)
                .pointerInput(Unit) { awaitPointerEventScope { while (true) awaitPointerEvent() } }
                .windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Top + WindowInsetsSides.Horizontal)),
                contentAlignment = Alignment.Center) {
                Box(Modifier.widthIn(max = Metrics.pageWidth)) { PageHeader(title, actions, brand, back) }
            }
            dock(route == null)
        }
    }) { next, close -> BrowseStack(music, add, settings, pager, bottom, backEnabled, next, close, dock, root) }
}
