package dev.mcrate.android

import androidx.compose.animation.animateColorAsState
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.material.icons.automirrored.rounded.KeyboardArrowRight
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp

internal class PageActions(val add: () -> Unit, val theme: () -> Unit, val collection: (CollectionKind?) -> Unit)

internal enum class CollectionKind(val title: String, val icon: ImageVector, val empty: String) {
    Local("Локальные", Icons.Rounded.LibraryMusic, "Добавьте аудиофайлы с устройства"),
    Likes("Любимые", Icons.Rounded.Favorite, "Нажмите на сердечко рядом с треком"),
    History("Недавно слушали", Icons.Rounded.History, "Здесь появятся прослушанные треки");

    fun songs(library: LibraryState) = when (this) {
        Local -> library.tracks
        Likes -> library.likes
        History -> library.history
    }
}

@Composable
internal fun CollectionPage(
    music: Music, list: LazyListState, padding: PaddingValues, actions: PageActions, category: CollectionKind?,
) {
    if (category == null) {
        LazyColumn(Modifier.fillMaxSize(), state = list, contentPadding = padding) {
            item { PageHeader("Коллекция", actions) }
            item {
                val colors = MaterialTheme.colorScheme
                Row(Modifier.fillMaxWidth().padding(horizontal = Metrics.gutter, vertical = Metrics.gap)
                    .pressAction(action = actions.add).background(colors.primaryContainer).padding(18.dp),
                    verticalAlignment = Alignment.CenterVertically) {
                    Icon(Icons.Rounded.LibraryAdd, null, tint = colors.onPrimaryContainer)
                    Text("Добавить музыку", Modifier.padding(start = 14.dp), style = MaterialTheme.typography.titleMedium,
                        color = colors.onPrimaryContainer, fontWeight = androidx.compose.ui.text.font.FontWeight.Bold)
                }
            }
            items(listOf(CollectionKind.Likes, CollectionKind.Local, CollectionKind.History)) { kind ->
                Row(Modifier.fillMaxWidth().padding(horizontal = Metrics.gap).pressAction { actions.collection(kind) }
                    .heightIn(min = 60.dp).padding(horizontal = Metrics.gap), verticalAlignment = Alignment.CenterVertically) {
                    Icon(kind.icon, null)
                    Text(kind.title, Modifier.padding(horizontal = 16.dp).weight(1f), style = MaterialTheme.typography.titleMedium)
                    Text(kind.songs(music.library).size.toString(), color = MaterialTheme.colorScheme.onSurfaceVariant)
                    Icon(Icons.AutoMirrored.Rounded.KeyboardArrowRight, null)
                }
            }
            if (music.library.history.isNotEmpty()) item {
                AlbumShelf(music.library.history.distinctBy { it.id }.take(12), music)
            }
        }
        return
    }
    val tracks = category.songs(music.library)
    LazyColumn(Modifier.fillMaxSize(), state = rememberLazyListState(), contentPadding = padding) {
        item { PageHeader(category.title, actions, back = { actions.collection(null) }) }
        if (tracks.isEmpty()) item {
            EmptyState(category.icon, category.empty) {
                if (category == CollectionKind.Local) Button(onClick = actions.add) { Text("Добавить музыку") }
            }
        } else {
            item { CountText("Треков: ${tracks.size}") }
            trackList(music, tracks, category.name)
        }
    }
}

private val providers = listOf("soundcloud", "youtube")

@Composable
internal fun SearchPage(music: Music, list: LazyListState, padding: PaddingValues, actions: PageActions) {
    val state by music.app.search.collectAsState()
    var query by rememberSaveable { mutableStateOf(state.query) }
    var source by rememberSaveable { mutableStateOf(state.source.takeIf { it in providers } ?: providers.first()) }
    val focus = LocalFocusManager.current
    fun request(text: String, typing: Boolean) {
        query = text
        if (!typing) focus.clearFocus()
        list.requestScrollToItem(0)
        music.app.searchTracks(text, source, typing)
    }
    fun submit() {
        focus.clearFocus()
        if (state.error != null || state.query != query.trim() || state.source != source) request(query, false)
    }
    LazyColumn(Modifier.fillMaxSize(), state = list, contentPadding = padding) {
        item { PageHeader("Поиск", actions) }
        item { SearchBox(query, { request(it, true) }, ::submit) }
        item {
            ChoiceBar(providers, source, ::sourceName) { provider ->
                if (source != provider) {
                    source = provider
                    request(query, false)
                }
            }
        }
        when {
            query.isBlank() || query.trim() != state.query || source != state.source -> item {
                EmptyState(Icons.Rounded.Headphones, "Найдите трек или исполнителя в ${sourceName(source)}")
            }
            state.loading -> item {
                Box(Modifier.fillMaxWidth().padding(Metrics.cardRadius), contentAlignment = Alignment.Center) {
                    CircularProgressIndicator()
                }
            }
            state.error != null -> item {
                EmptyState(Icons.Rounded.CloudOff, state.error ?: "Не удалось выполнить поиск") {
                    FilledTonalButton(onClick = ::submit) { Text("Повторить") }
                }
            }
            state.tracks.isEmpty() -> item { EmptyState(Icons.Rounded.Search, "Ничего не найдено. Измените запрос") }
            else -> {
                if (state.suggestions.isNotEmpty()) item {
                    LazyRow(Modifier.shelfInput(), contentPadding = PaddingValues(horizontal = Metrics.gutter),
                        horizontalArrangement = Arrangement.spacedBy(Metrics.inset)) {
                        items(state.suggestions) { text ->
                            SuggestionChip(onClick = { request(text, false) }, shape = CircleShape,
                                label = { Text(text, maxLines = 1) })
                        }
                    }
                }
                item { CountText("Найдено: ${state.tracks.size}") }
                trackList(music, state.tracks, source)
            }
        }
    }
}

@Composable
private fun SearchBox(query: String, change: (String) -> Unit, submit: () -> Unit) {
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
private fun <T> ChoiceBar(options: List<T>, selected: T, label: (T) -> String, select: (T) -> Unit) {
    val colors = MaterialTheme.colorScheme
    Row(Modifier.fillMaxWidth().padding(horizontal = Metrics.gutter).selectableGroup(),
        horizontalArrangement = Arrangement.spacedBy(4.dp)) {
        options.forEachIndexed { index, option ->
            val active = option == selected
            val fill by animateColorAsState(if (active) colors.primary else colors.surfaceContainerHigh, label = "Выбор")
            val left = if (index == 0 || active) Metrics.cardRadius else Metrics.inset
            val right = if (index == options.lastIndex || active) Metrics.cardRadius else Metrics.inset
            Box(Modifier.weight(1f).heightIn(min = Metrics.touch).clip(RoundedCornerShape(left, right, right, left))
                .background(fill).selectable(active, role = Role.Tab) { select(option) }, Alignment.Center) {
                Text(label(option), color = if (active) colors.onPrimary else colors.onSurface,
                    style = MaterialTheme.typography.labelLarge, maxLines = 1, overflow = TextOverflow.Ellipsis)
            }
        }
    }
}

@Composable
private fun CountText(text: String) {
    Text(text, Modifier.padding(horizontal = Metrics.gutter, vertical = Metrics.gap),
        color = MaterialTheme.colorScheme.onSurfaceVariant, style = MaterialTheme.typography.labelLarge)
}

@Composable
private fun EmptyState(icon: ImageVector, hint: String, action: @Composable () -> Unit = {}) {
    Column(Modifier.fillMaxWidth().padding(horizontal = Metrics.gutter, vertical = Metrics.touch),
        horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(Metrics.gap)) {
        Icon(icon, null, Modifier.size(Metrics.artwork), tint = MaterialTheme.colorScheme.primary)
        Text(hint, style = MaterialTheme.typography.bodyLarge, color = MaterialTheme.colorScheme.onSurfaceVariant,
            textAlign = androidx.compose.ui.text.style.TextAlign.Center)
        action()
    }
}
