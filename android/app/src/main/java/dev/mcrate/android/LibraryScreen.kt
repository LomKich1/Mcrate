package dev.mcrate.android

import androidx.activity.compose.BackHandler
import androidx.compose.animation.*
import androidx.compose.animation.core.Spring
import androidx.compose.animation.core.animateDpAsState
import androidx.compose.animation.core.spring
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Home
import androidx.compose.material.icons.rounded.LibraryMusic
import androidx.compose.material.icons.rounded.Search
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.media3.common.Player

internal enum class Tab(val title: String, val icon: ImageVector) {
    Home("Главная", Icons.Rounded.Home),
    Search("Поиск", Icons.Rounded.Search),
    Collection("Коллекция", Icons.Rounded.LibraryMusic),
}

/// Состояние маршрутов не зависит от подключения MediaController после сворачивания.
@Composable
internal fun LibraryScreen(player: Player?, failed: Boolean, onAdd: () -> Unit) {
    val app = LocalContext.current.applicationContext as McrateApplication
    val library by app.library.collectAsState()
    val search by app.search.collectAsState()
    val playback = rememberPlayback(player)
    val queue by app.playlists.collectAsState()
    val song = remember(playback.item, library, search.tracks, queue) {
        playback.item?.let { item ->
            sequenceOf(library.history, library.tracks, library.likes, search.tracks, queue?.songs.orEmpty())
                .flatMap { it.asSequence() }.firstOrNull { it.id == item.mediaId }
        }
    }
    val likedIds = remember(library.likes) { library.likes.mapTo(hashSetOf()) { it.id } }
    val music = Music(app, library, playback, song, likedIds)
    var tab by rememberSaveable { mutableStateOf(Tab.Home) }
    var expanded by rememberSaveable { mutableStateOf(false) }
    val focus = LocalFocusManager.current
    val snackbar = remember { SnackbarHostState() }
    val message by app.message.collectAsState()
    LaunchedEffect(message) {
        message?.let {
            snackbar.showSnackbar(it, withDismissAction = true, duration = SnackbarDuration.Short)
            app.clearMessage()
        }
    }
    fun navigate(next: Tab) {
        focus.clearFocus()
        tab = next
    }
    BackHandler(expanded || tab != Tab.Home) {
        if (expanded) expanded = false else navigate(Tab.Home)
    }
    McrateTheme { openTheme ->
        val connected = player != null && playback.item != null
        val showPlayer = expanded && connected
        val keyboard = WindowInsets.ime.getBottom(LocalDensity.current) > 0
        Backdrop(content = {
            Browse(music, tab, failed, onAdd, openTheme, ::navigate)
        }) {
            if (!keyboard && !showPlayer) {
                Dock(tab, ::navigate) {
                    if (connected) MiniPlayer(music, player) { expanded = true }
                }
            }
            if (player != null && playback.item != null) {
                PlayerOverlay(showPlayer, music, player) { expanded = false }
            }
            val clearance = if (showPlayer || keyboard) Metrics.inset else dockClearance(connected)
            SnackbarHost(snackbar, Modifier.align(Alignment.BottomCenter).safeDrawingPadding().padding(bottom = clearance))
        }
    }
}

/// Высота навигации и мини-плеера учитывается в конце списков, не обрезая прокрутку под стеклом.
private val navHeight = 60.dp
internal val miniHeight = 76.dp
private fun dockClearance(hasPlayer: Boolean) = navHeight + Metrics.gutter +
    if (hasPlayer) miniHeight + Metrics.gap else 0.dp

@Composable
private fun Browse(
    music: Music, tab: Tab, failed: Boolean, onAdd: () -> Unit, openTheme: () -> Unit, navigate: (Tab) -> Unit,
) {
    var category by rememberSaveable { mutableStateOf(CollectionKind.Local) }
    val home = rememberLazyListState()
    val collection = rememberLazyListState()
    val results = rememberLazyListState()
    val keyboard = WindowInsets.ime.getBottom(LocalDensity.current) > 0
    val bottom = if (keyboard) Metrics.gutter else dockClearance(music.playback.item != null)
    val padding = PaddingValues(bottom = bottom)
    Column(Modifier.safeDrawingPadding().fillMaxSize(), horizontalAlignment = Alignment.CenterHorizontally) {
        if (failed) Text("Не удалось подключиться к плееру. Откройте приложение снова.",
            Modifier.padding(Metrics.gap), color = MaterialTheme.colorScheme.error)
        AnimatedContent(tab, Modifier.widthIn(max = Metrics.pageWidth).fillMaxSize(), label = "Страница",
            transitionSpec = {
                val direction = targetState.ordinal.compareTo(initialState.ordinal)
                (fadeIn() + slideInHorizontally { direction * it / 8 }) togetherWith
                    (fadeOut() + slideOutHorizontally { -direction * it / 8 })
            }) { page ->
            val actions = PageActions(onAdd, openTheme) { selection ->
                category = selection
                collection.requestScrollToItem(0)
                navigate(Tab.Collection)
            }
            when (page) {
                Tab.Home -> HomePage(music, home, padding, actions) { navigate(Tab.Search) }
                Tab.Search -> SearchPage(music, results, padding, actions)
                Tab.Collection -> CollectionPage(music, collection, padding, actions, category)
            }
        }
    }
}

@Composable
private fun BoxScope.Dock(tab: Tab, navigate: (Tab) -> Unit, player: @Composable () -> Unit) {
    Column(
        Modifier.align(Alignment.BottomCenter).safeDrawingPadding().widthIn(max = Metrics.playerWidth)
            .padding(horizontal = Metrics.gap).padding(bottom = Metrics.gap),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(Metrics.inset),
    ) {
        player()
        FloatingNav(tab, navigate)
    }
}

/// Индикатор скользит независимо от раскрытия подписи, как в FloatingPillNav.
@Composable
private fun FloatingNav(tab: Tab, navigate: (Tab) -> Unit) {
    val colors = MaterialTheme.colorScheme
    val compact = 58.dp
    val wide = 152.dp
    val offset by animateDpAsState(compact * tab.ordinal,
        spring(dampingRatio = Spring.DampingRatioLowBouncy, stiffness = Spring.StiffnessMediumLow), label = "Маркер")
    FloatingSurface(Modifier.height(navHeight), CircleShape) {
        Box(Modifier.padding(6.dp)) {
            Spacer(Modifier.offset(x = offset).size(wide, Metrics.touch).background(colors.primary, CircleShape))
            Row(Modifier.selectableGroup(), verticalAlignment = Alignment.CenterVertically) {
                Tab.entries.forEach { item ->
                    val active = item == tab
                    val width by animateDpAsState(if (active) wide else compact, label = "Вкладка")
                    val tint by animateColorAsState(if (active) colors.onPrimary else colors.onSurfaceVariant, label = "Тон")
                    Row(Modifier.size(width, Metrics.touch).clip(CircleShape)
                        .selectable(active, role = Role.Tab) { navigate(item) },
                        horizontalArrangement = Arrangement.Center, verticalAlignment = Alignment.CenterVertically) {
                        Icon(item.icon, if (active) null else item.title, tint = tint)
                        if (active) Text(item.title, Modifier.padding(start = Metrics.inset), color = tint,
                            style = MaterialTheme.typography.labelLarge, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    }
                }
            }
        }
    }
}
