package dev.mcrate.android

import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.pager.PagerState
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.unit.Dp

internal sealed interface Destination {
    val title: String
    data object Import : Destination { override val title = "Импорт треков" }
    data class Category(val kind: CollectionKind) : Destination { override val title = kind.title }
    data class Selection(val mix: Mix) : Destination { override val title = mix.title }
    enum class Feed(override val title: String) : Destination {
        Daily("Дневной дроп"), Weekly("Недельный дроп"),
    }
}

/// Плеер расположен над всеми страницами. Переход из него продолжает именно верхний уровень стека.
internal class BrowseNavigator {
    private val levels = mutableStateListOf<State<(Destination) -> Unit>>()

    @Composable
    fun Register(open: (Destination) -> Unit): Boolean {
        val latest = rememberUpdatedState(open)
        DisposableEffect(this) {
            levels.add(latest)
            onDispose { levels.remove(latest) }
        }
        return levels.lastOrNull() === latest
    }

    fun artist(song: Song) { levels.lastOrNull()?.value?.invoke(ArtistPage(song)) }
}

/// Каждый уровень оставляет на месте свою страницу и её позицию прокрутки.
@Composable
internal fun BrowseStack(
    music: Music, add: () -> Unit, settings: () -> Unit, pager: PagerState, bottom: Dp,
    backEnabled: Boolean, navigator: BrowseNavigator, route: Destination? = null, back: (() -> Unit)? = null,
    dock: @Composable BoxScope.(Boolean) -> Unit,
    root: @Composable (PageActions, PaddingValues) -> Unit,
) {
    val focus = LocalFocusManager.current
    SettingsPush<Destination>(parallax = false, backEnabled = backEnabled, underlay = { push ->
        val actions = PageActions(add, settings) { next ->
            focus.clearFocus()
            if (next != route && !(next is ArtistPage && route is ArtistPage && route.sameArtist(next))) push(next)
        }
        val topPage = navigator.Register(actions.open)
        val tab = Tab.entries[pager.currentPage]
        val brand = route == null && tab == Tab.Home
        val title = route?.title ?: if (brand) "Mcrate" else tab.title
        val top = WindowInsets.safeDrawing.asPaddingValues().calculateTopPadding() + Metrics.touch + Metrics.gap * 2
        val padding = PaddingValues(top = top, bottom = if (route == null) bottom else (bottom - navHeight).coerceAtLeast(Metrics.gutter))
        Backdrop(content = {
            val openDetail: (Destination?) -> Unit = { if (it != null) actions.open(it) else back?.invoke() }
            CompositionLocalProvider(LocalDetail provides openDetail) {
                Box(Modifier.fillMaxSize().windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Horizontal + WindowInsetsSides.Bottom)),
                    contentAlignment = Alignment.TopCenter) {
                    Box(Modifier.widthIn(max = Metrics.pageWidth).fillMaxSize()) {
                        when (route) {
                            null -> root(actions, padding)
                            Destination.Import -> ImportSources(padding, actions.open)
                            is ImportSource -> ImportPage(music, padding, route, route == ImportSource.Vk) { back?.invoke() }
                            is LinkImport -> ImportPage(music, padding, route.source, true) { back?.invoke() }
                            is Destination.Category -> CollectionPage(music, rememberLazyListState(), padding, actions, route.kind)
                            is Detail -> DetailPage(music, route, padding)
                            is ArtistPage -> ArtistOverview(music, route, padding, actions.open)
                            is ArtistAlbums -> ArtistAlbumList(route, padding, actions.open)
                            is CloudPage -> CloudLibrary(music, route, padding, actions.open, back)
                            else -> DiscoveryPage(music, route, padding)
                        }
                    }
                }
            }
        }) {
            // Граница размытия и контент шапки независимы. Не заходим в системную строку.
            val edgeLift = with(LocalDensity.current) { 14.toDp() }
            val headerLift = minOf(edgeLift * 2, Metrics.gap)
            PageEdge(top - edgeLift)
            Box(Modifier.fillMaxWidth().height(top - edgeLift)
                .pointerInput(Unit) { awaitPointerEventScope { while (true) awaitPointerEvent() } }
                .windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Top + WindowInsetsSides.Horizontal)),
                contentAlignment = Alignment.Center) {
                Box(Modifier.align(Alignment.TopCenter).widthIn(max = Metrics.pageWidth).padding(top = Metrics.gap - headerLift)) {
                    PageHeader(title, actions, back)
                }
            }
            if (topPage) dock(route == null)
        }
    }) { next, close -> BrowseStack(music, add, settings, pager, bottom, backEnabled, navigator, next, close, dock, root) }
}
