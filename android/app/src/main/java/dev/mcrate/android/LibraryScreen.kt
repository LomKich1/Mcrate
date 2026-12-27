package dev.mcrate.android

import androidx.activity.compose.BackHandler
import androidx.compose.animation.core.snap
import androidx.compose.animation.core.spring
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.background
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.pager.HorizontalPager
import androidx.compose.foundation.pager.PagerDefaults
import androidx.compose.foundation.pager.PagerState
import androidx.compose.foundation.pager.rememberPagerState
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Home
import androidx.compose.material.icons.rounded.LibraryMusic
import androidx.compose.material.icons.rounded.Search
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.saveable.rememberSaveableStateHolder
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.unit.dp
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.media3.common.Player
import kotlinx.coroutines.flow.drop
import kotlinx.coroutines.launch

internal enum class Tab(val title: String, val icon: ImageVector) {
    Home("Главная", Icons.Rounded.Home),
    Search("Поиск", Icons.Rounded.Search),
    Collection("Коллекция", Icons.Rounded.LibraryMusic),
}

/// Состояние маршрутов не зависит от подключения MediaController после сворачивания.
@Composable
internal fun LibraryScreen(player: Player?, failed: Boolean, onAdd: () -> Unit) {
    val app = LocalContext.current.applicationContext as McrateApplication
    val music = rememberMusic(app, player)
    val pager = rememberPagerState { Tab.entries.size }
    // Смена стеклянной подложки пересоздаёт дерево страниц, но не их запросы и прокрутку.
    val pages = rememberSaveableStateHolder()
    val collection = rememberLazyListState()
    var category by rememberSaveable { mutableStateOf<CollectionKind?>(null) }
    var detail by remember { mutableStateOf<Detail?>(null) }
    val shelfTouch = remember { mutableStateOf(false) }
    var expanded by rememberSaveable { mutableStateOf(false) }
    val snackbar = remember { SnackbarHostState() }
    val message by app.message.collectAsState()
    LaunchedEffect(message) {
        message?.let {
            snackbar.showSnackbar(it, withDismissAction = true, duration = SnackbarDuration.Short)
            app.clearMessage()
        }
    }
    McrateTheme { openTheme ->
        val navigate = rememberNavigation(pager)
        val connected = player != null && music.playback.item != null
        val showPlayer = expanded && connected
        val keyboard = WindowInsets.ime.getBottom(LocalDensity.current) > 0
        val motion = rememberPlayerMotion(showPlayer) { expanded = it }
        BackHandler(expanded || pager.currentPage != Tab.Home.ordinal || pager.isScrollInProgress) {
            when {
                expanded -> expanded = false
                pager.currentPage == Tab.Collection.ordinal && detail != null -> detail = null
                pager.currentPage == Tab.Collection.ordinal && category != null -> category = null
                else -> navigate(Tab.Home)
            }
        }
        val actions = PageActions(onAdd, openTheme) { category = it; detail = null }
        val openDetail: (Detail?) -> Unit = { next ->
            detail = next
            if (next != null) {
                category = next.kind
                if (pager.currentPage != Tab.Collection.ordinal) navigate(Tab.Collection)
            }
        }
        Backdrop(content = {
            CompositionLocalProvider(LocalShelfTouch provides shelfTouch, LocalDetail provides openDetail) {
                Browse(pager, failed, if (keyboard) Metrics.gutter else dockClearance(connected)) { tab, padding ->
                    pages.SaveableStateProvider(tab.name) {
                        when (tab) {
                            Tab.Home -> HomePage(music, rememberLazyListState(), padding, actions) { navigate(Tab.Search) }
                            Tab.Search -> SearchPage(music, rememberLazyListState(), padding, actions)
                            Tab.Collection -> CollectionPage(music, collection, padding, actions, category, detail)
                        }
                    }
                }
            }
        }) {
            // Список виден под статус-баром, но часы читаются даже на ярких обложках.
            Spacer(Modifier.fillMaxWidth().windowInsetsTopHeight(WindowInsets.statusBars)
                .background(MaterialTheme.colorScheme.surface.copy(.55f)))
            val dockVisible = !keyboard && (motion.progress < 1f || (!showPlayer && motion.dragging))
            if (dockVisible) PageEdge(dockClearance(connected))
            if (connected && (motion.progress > 0f || showPlayer)) {
                PlayerOverlay(motion, music, player) { expanded = false }
            }
            if (dockVisible) {
                Dock(pager, navigate, motion) {
                    if (connected) MiniPlayer(motion, music, player) { expanded = true }
                }
            }
            val clearance = if (showPlayer || keyboard) Metrics.inset else dockClearance(connected)
            SnackbarHost(snackbar, Modifier.align(Alignment.BottomCenter).safeDrawingPadding().padding(bottom = clearance))
        }
    }
}

@Composable
private fun rememberMusic(app: McrateApplication, player: Player?): Music {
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
    return Music(app, library, playback, song, likedIds)
}

/// Переходы по кнопкам и после протягивания продолжаются от фактической позиции страницы.
@Composable
private fun rememberNavigation(pager: PagerState): (Tab) -> Unit {
    val scope = rememberCoroutineScope()
    val focus = LocalFocusManager.current
    val reduceMotion = LocalReduceMotion.current
    LaunchedEffect(pager, focus) {
        snapshotFlow { pager.settledPage }.drop(1).collect { focus.clearFocus() }
    }
    return { tab ->
        focus.clearFocus()
        scope.launch {
            if (reduceMotion) pager.scrollToPage(tab.ordinal) else pager.animateScrollToPage(tab.ordinal)
        }
    }
}

/// Высота навигации и мини-плеера учитывается в конце списков, не обрезая прокрутку под стеклом.
internal val miniHeight = 76.dp
private fun dockClearance(hasPlayer: Boolean) = navHeight + Metrics.gutter +
    if (hasPlayer) miniHeight + Metrics.gap else 0.dp

@Composable
private fun Browse(
    pager: PagerState, failed: Boolean, bottom: androidx.compose.ui.unit.Dp,
    content: @Composable (Tab, PaddingValues) -> Unit,
) {
    val safe = WindowInsets.safeDrawing
    val padding = PaddingValues(top = if (failed) 0.dp else safe.asPaddingValues().calculateTopPadding(), bottom = bottom)
    Column(Modifier.windowInsetsPadding(safe.only(WindowInsetsSides.Horizontal + WindowInsetsSides.Bottom))
        .fillMaxSize(), horizontalAlignment = Alignment.CenterHorizontally) {
        if (failed) Text("Не удалось подключиться к плееру. Откройте приложение снова.",
            Modifier.statusBarsPadding().padding(Metrics.gap), color = MaterialTheme.colorScheme.error)
        HorizontalPager(
            state = pager,
            userScrollEnabled = !LocalShelfTouch.current.value,
            modifier = Modifier.widthIn(max = Metrics.pageWidth).fillMaxSize(),
            key = { Tab.entries[it].name },
            flingBehavior = PagerDefaults.flingBehavior(pager, snapAnimationSpec = if (LocalReduceMotion.current) snap() else spring()),
        ) { index ->
            // Предзагруженная соседняя страница не должна дублировать действия TalkBack.
            val semantics = if (index == pager.currentPage) Modifier else Modifier.clearAndSetSemantics {}
            Box(Modifier.fillMaxSize().then(semantics)) { content(Tab.entries[index], padding) }
        }
    }
}

@Composable
private fun BoxScope.Dock(pager: PagerState, navigate: (Tab) -> Unit, motion: PlayerMotion, player: @Composable () -> Unit) {
    Column(
        Modifier.align(Alignment.BottomCenter).safeDrawingPadding().widthIn(max = Metrics.playerWidth)
            .padding(horizontal = Metrics.gap).padding(bottom = Metrics.gap),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(Metrics.inset),
    ) {
        player()
        Box(Modifier.graphicsLayer {
            alpha = (1f - motion.progress * 3f).coerceIn(0f, 1f)
            translationY = size.height * motion.progress
        }) { FloatingNav(pager, navigate) }
    }
}
