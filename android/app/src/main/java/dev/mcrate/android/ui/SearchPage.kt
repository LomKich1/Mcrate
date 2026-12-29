package dev.mcrate.android

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.animation.*
import androidx.compose.animation.core.tween
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.platform.testTag
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Clear
import androidx.compose.material.icons.rounded.Search
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import kotlinx.coroutines.flow.first

/// Оставляем под подсказками место для первых треков.
private const val SUGGESTION_LIMIT = 3

/// Оба сервиса используют один запрос и одну очередь воспроизведения в порядке показа.
@Composable
internal fun SearchPage(music: Music, list: LazyListState, padding: PaddingValues, visible: Boolean = true) {
    val coordinator = music.app.searchCoordinator
    val state by coordinator.state.collectAsState()
    val profiles by coordinator.artists.collectAsState()
    val matches = remember(state.query, state.tracks, profiles) { artistMatches(state.query, profiles.orEmpty(), state.tracks) }
    val open = LocalDetail.current
    val history = coordinator.history
    var filter by rememberSaveable { mutableStateOf(SearchFilter.All) }
    var query by rememberSaveable { mutableStateOf(state.query) }
    var editing by rememberSaveable { mutableStateOf(false) }
    val focus = LocalFocusManager.current
    fun finish() { editing = false; focus.clearFocus() }
    val hints = if (editing && WindowInsets.isImeVisible && query.isNotBlank() && query.trim() == state.query && state.source == "all")
        state.suggestions.take(SUGGESTION_LIMIT) else emptyList()
    fun request(text: String, typing: Boolean) {
        query = text
        if (text.isBlank()) filter = SearchFilter.All
        if (!typing) {
            finish()
            history.record(text)
        }
        list.requestScrollToItem(0)
        coordinator.searchTracks(text, "all", typing)
    }
    fun submit() {
        if (query.isBlank()) return
        finish()
        history.record(query)
        list.requestScrollToItem(0)
        if (state.source != "all" || state.query != query.trim()) coordinator.searchTracks(query, "all")
        else if (state.error != null) coordinator.retry()
    }
    fun openArtist(match: ArtistMatch) {
        finish()
        history.record(match.page, match.avatar)
        open(match.page)
    }
    fun closeSearch() {
        finish()
        if (query.isNotEmpty()) request("", true) else list.requestScrollToItem(0)
    }
    val active = editing || query.isNotEmpty()
    BackHandler(visible && active) { closeSearch() }
    Column(Modifier.fillMaxSize().padding(top = padding.calculateTopPadding())) {
        SearchField(Modifier.onFocusChanged {
            if (it.isFocused) {
                if (!editing && query.isBlank()) list.requestScrollToItem(0)
                editing = true
            }
        }, query, { request(it, true) }, ::submit, if (active) ::closeSearch else null)
        SearchHints(hints) { request(it, false) }
        LazyColumn(Modifier.weight(1f).fillMaxWidth(), state = list, contentPadding = PaddingValues(bottom = padding.calculateBottomPadding())) {
        if (query.isBlank()) {
            if (editing) recentSearches(history) { entry ->
                finish()
                if (entry.song == null && entry.artist == null) request(entry.title, false)
                else {
                    history.record(entry)
                    if (entry.song != null) music.app.play(entry.song) else open(entry.artist)
                }
            } else vibeGrid { request(it, false) }
            return@LazyColumn
        }
        if (query.trim() != state.query || state.source != "all") return@LazyColumn
        item { SearchFilters(filter) { filter = it; list.requestScrollToItem(0) } }
        if (filter == SearchFilter.Artists) {
            artistResults(matches, ::openArtist)
            if (state.loading || profiles == null) item { LoadingRow() }
            else if (matches.isEmpty()) item { SearchHint(state.error ?: "Исполнители не найдены") }
            return@LazyColumn
        }
        if (filter == SearchFilter.All && profiles == null && state.tracks.isEmpty() && state.error == null) {
            item { LoadingRow() }
            return@LazyColumn
        }
        if (filter == SearchFilter.All && matches.isNotEmpty()) {
            item(key = "artists:${state.query}") { ArtistShelf(matches, ::openArtist) }
            if (state.tracks.isNotEmpty()) item { SearchHeading("Треки") }
            else if (!state.loading && state.error == null) return@LazyColumn
        }
        trackList(music, state.tracks, state.source, onSelect = { song -> finish(); history.record(song) })
        val footer = "search-footer:${state.tracks.size}"
        item(key = footer) { SearchFooter(state, coordinator, list, footer) }
        }
    }
}

@Composable
internal fun SearchField(modifier: Modifier, query: String, change: (String) -> Unit, submit: () -> Unit, back: (() -> Unit)?, hint: String = "Трек или исполнитель") {
    TextField(value = query, onValueChange = change, singleLine = true,
        modifier = modifier.fillMaxWidth().padding(horizontal = Metrics.gutter).padding(bottom = Metrics.gap),
        shape = CircleShape,
        placeholder = { Text(hint, maxLines = 1, overflow = TextOverflow.Ellipsis) },
        leadingIcon = {
            PlainAction(if (back != null) "Закрыть поиск" else "Найти", back ?: submit, enabled = back != null || query.isNotBlank()) {
                SearchMorph(back != null)
            }
        },
        trailingIcon = {
            if (query.isNotEmpty()) PlainAction("Очистить", { change("") }) { Icon(Icons.Rounded.Clear, null) }
        },
        keyboardOptions = KeyboardOptions(imeAction = ImeAction.Search),
        keyboardActions = KeyboardActions(onSearch = { submit() }),
        colors = TextFieldDefaults.colors(focusedIndicatorColor = Color.Transparent, unfocusedIndicatorColor = Color.Transparent))
}

/// До конца затухания сохраняем старые строки, но не принимаем повторное нажатие.
@Composable
internal fun SearchHints(hints: List<String>, select: (String) -> Unit) {
    val reduced = LocalReduceMotion.current
    var shown by remember { mutableStateOf(hints) }
    if (hints.isNotEmpty()) SideEffect { shown = hints }
    AnimatedVisibility(visible = hints.isNotEmpty(),
        enter = if (reduced) EnterTransition.None else fadeIn(tween(170)) + expandVertically(tween(220), expandFrom = Alignment.Top),
        exit = if (reduced) ExitTransition.None else fadeOut(tween(150)) + shrinkVertically(tween(220), shrinkTowards = Alignment.Top)) {
        Column(Modifier.testTag("searchHints")) {
            hints.ifEmpty { shown }.forEach { text -> SearchSuggestion(text) { if (text in hints) select(text) } }
        }
    }
}

@Composable
private fun SearchSuggestion(text: String, select: () -> Unit) {
    Row(Modifier.fillMaxWidth().padding(horizontal = Metrics.inset).pressAction(action = select)
        .heightIn(min = Metrics.touch).padding(horizontal = Metrics.gap),
        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Metrics.gap)) {
        Icon(Icons.Rounded.Search, null, tint = MaterialTheme.colorScheme.onSurfaceVariant)
        Text(text, style = MaterialTheme.typography.bodyLarge, maxLines = 1, overflow = TextOverflow.Ellipsis)
    }
}

@Composable
private fun SearchFooter(state: SearchState, coordinator: SearchCoordinator, list: LazyListState, key: String) {
    Column(Modifier.fillMaxWidth().padding(Metrics.gap), horizontalAlignment = Alignment.CenterHorizontally) {
        if (state.loading) {
            LoadingMark()
            return@Column
        }
        if (state.error != null) {
            SearchHint(state.error)
            FilledTonalButton(onClick = coordinator::retry) { Text("Повторить") }
        }
        if (coordinator.canLoadMore()) {
            if (!coordinator.autoLoadMore) {
                TextButton(onClick = coordinator::loadMore) { Text("Загрузить ещё") }
            } else {
                // LazyColumn может подготовить подвал заранее. Ждём, пока он действительно появится на экране.
                LaunchedEffect(list, state.query, key) {
                    snapshotFlow { list.layoutInfo.visibleItemsInfo.lastOrNull()?.key }.first { it == key }
                    if (coordinator.state.value == state) coordinator.loadMore()
                }
            }
        } else if (state.tracks.isEmpty() && state.error == null) SearchHint("Ничего не найдено")
    }
}

@Composable
private fun SearchHint(text: String) {
    Text(text, Modifier.fillMaxWidth().padding(Metrics.gutter), textAlign = TextAlign.Center,
        style = MaterialTheme.typography.bodyLarge, color = MaterialTheme.colorScheme.onSurfaceVariant)
}
