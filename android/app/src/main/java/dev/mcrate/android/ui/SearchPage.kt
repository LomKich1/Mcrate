package dev.mcrate.android

import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.items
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
internal fun SearchPage(music: Music, list: LazyListState, padding: PaddingValues, actions: PageActions) {
    val coordinator = music.app.searchCoordinator
    val state by coordinator.state.collectAsState()
    var query by rememberSaveable { mutableStateOf(state.query) }
    var editing by rememberSaveable { mutableStateOf(false) }
    val focus = LocalFocusManager.current
    fun request(text: String, typing: Boolean) {
        query = text
        editing = typing && text.isNotBlank()
        if (!typing) focus.clearFocus()
        list.requestScrollToItem(0)
        coordinator.searchTracks(text, "all", typing)
    }
    fun submit() {
        editing = false
        focus.clearFocus()
        list.requestScrollToItem(0)
        if (state.source != "all" || state.query != query.trim()) coordinator.searchTracks(query, "all")
        else if (state.error != null) coordinator.retry()
    }
    LazyColumn(Modifier.fillMaxSize(), state = list, contentPadding = padding) {
        item { PageHeader("Поиск", actions) }
        item { SearchField(query, { request(it, true) }, ::submit) }
        if (query.isBlank() || query.trim() != state.query || state.source != "all") {
            item { SearchHint("Найдите трек или исполнителя в SoundCloud и YouTube Music") }
            return@LazyColumn
        }
        if (editing) items(state.suggestions.take(SUGGESTION_LIMIT), key = { "hint:$it" }) { text ->
            SearchSuggestion(text) { request(text, false) }
        }
        trackList(music, state.tracks, state.source)
        val footer = "search-footer:${state.tracks.size}"
        item(key = footer) { SearchFooter(state, coordinator, list, footer) }
    }
}

@Composable
private fun SearchField(query: String, change: (String) -> Unit, submit: () -> Unit) {
    TextField(value = query, onValueChange = change, singleLine = true,
        modifier = Modifier.fillMaxWidth().padding(horizontal = Metrics.gutter).padding(bottom = Metrics.gap),
        shape = CircleShape,
        placeholder = { Text("Трек или исполнитель", maxLines = 1, overflow = TextOverflow.Ellipsis) },
        leadingIcon = { PlainAction("Найти", submit, enabled = query.isNotBlank()) { Icon(Icons.Rounded.Search, null) } },
        trailingIcon = {
            if (query.isNotEmpty()) PlainAction("Очистить", { change("") }) { Icon(Icons.Rounded.Clear, null) }
        },
        keyboardOptions = KeyboardOptions(imeAction = ImeAction.Search),
        keyboardActions = KeyboardActions(onSearch = { submit() }),
        colors = TextFieldDefaults.colors(focusedIndicatorColor = Color.Transparent, unfocusedIndicatorColor = Color.Transparent))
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
            CircularProgressIndicator()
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
        } else if (state.tracks.isEmpty() && state.error == null) SearchHint("Ничего не найдено. Измените запрос")
    }
}

@Composable
private fun SearchHint(text: String) {
    Text(text, Modifier.fillMaxWidth().padding(Metrics.gutter), textAlign = TextAlign.Center,
        style = MaterialTheme.typography.bodyLarge, color = MaterialTheme.colorScheme.onSurfaceVariant)
}
