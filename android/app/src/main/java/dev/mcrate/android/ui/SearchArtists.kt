package dev.mcrate.android

import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.*
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.*
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import uniffi.mcrate_ffi.CloudProfile

internal enum class SearchFilter(val label: String) { All("Все"), Tracks("Треки"), Artists("Исполнители") }
internal data class ArtistMatch(val page: ArtistPage, val avatar: String?) {
    val key = "${page.source}:${page.id ?: page.title.lowercase()}"
}

internal fun artistMatches(query: String, profiles: List<CloudProfile>, tracks: List<Song>): List<ArtistMatch> {
    val found = profiles.map { ArtistMatch(ArtistPage(it.name, "soundcloud", it.id), it.avatar) }
    // У YouTube Music нет отдельной выдачи профилей. Берём авторов из метаданных,
    // а не из заголовков роликов. Не объединяем одноимённые аккаунты разных сервисов.
    val fromTracks = tracks.asSequence().filter { it.artist.isNotBlank() }
        .map { ArtistMatch(ArtistPage(it), it.cover) }.distinctBy { it.key }.take(40).toList()
    return (found + fromTracks).distinctBy { it.key }.sortedBy {
        when {
            it.page.title.equals(query, ignoreCase = true) -> 0
            it.page.title.contains(query, ignoreCase = true) -> 1
            it.page.seed != null -> 2
            else -> 3
        }
    }
}

@Composable
internal fun SearchFilters(selected: SearchFilter, select: (SearchFilter) -> Unit) {
    LazyRow(Modifier.fillMaxWidth().shelfInput(), contentPadding = PaddingValues(horizontal = Metrics.gutter),
        horizontalArrangement = Arrangement.spacedBy(4.dp)) {
        items(SearchFilter.entries) { filter ->
            val active = selected == filter
            FilterChip(active, { select(filter) }, label = { Text(filter.label) },
                shape = RoundedCornerShape(if (active) 24.dp else 12.dp),
                colors = FilterChipDefaults.filterChipColors(containerColor = MaterialTheme.colorScheme.surfaceContainerHigh,
                    selectedContainerColor = MaterialTheme.colorScheme.primary,
                    selectedLabelColor = MaterialTheme.colorScheme.onPrimary), border = null)
        }
    }
}

@Composable
internal fun ArtistShelf(matches: List<ArtistMatch>, open: (ArtistMatch) -> Unit) {
    SearchHeading("Исполнители")
    LazyRow(Modifier.shelfInput(), contentPadding = PaddingValues(horizontal = Metrics.gutter),
        horizontalArrangement = Arrangement.spacedBy(Metrics.inset)) {
        items(matches.take(10), key = { it.key }) { match ->
            Column(Modifier.width(114.dp).pressAction { open(match) }.padding(vertical = 4.dp),
                horizontalAlignment = Alignment.CenterHorizontally) {
                Cover(match.avatar, Modifier.size(100.dp), 50.dp)
                Spacer(Modifier.height(Metrics.inset))
                ArtistLabel(match)
            }
        }
    }
}

internal fun LazyListScope.artistResults(matches: List<ArtistMatch>, open: (ArtistMatch) -> Unit) {
    items(matches, key = { "profile:${it.key}" }) { match ->
        Row(Modifier.fillMaxWidth().padding(horizontal = Metrics.gap).pressAction { open(match) }.padding(Metrics.inset),
            verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Metrics.gap)) {
            Cover(match.avatar, Modifier.size(56.dp), 28.dp)
            Column { ArtistLabel(match) }
        }
    }
}

@Composable
private fun ArtistLabel(match: ArtistMatch) {
    Text(match.page.title, style = MaterialTheme.typography.titleSmall, maxLines = 1, overflow = TextOverflow.Ellipsis)
    Text(sourceName(match.page.source), style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
}
