package dev.mcrate.android

import android.content.SharedPreferences
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.items
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Close
import androidx.compose.material.icons.rounded.History
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import org.json.JSONArray
import org.json.JSONObject

internal data class RecentSearch(val title: String, val song: Song? = null, val artist: ArtistPage? = null, val image: String? = null) {
    val key = when {
        song != null -> "track:${song.id}"
        artist != null -> "artist:${artist.source}:${artist.id ?: title.lowercase()}"
        else -> "query:${title.lowercase()}"
    }

    fun json(): JSONObject = JSONObject().apply {
        put("title", title); put("image", image)
        song?.let {
            put("song", it.id); put("artist", it.artist); put("duration", it.duration)
            put("album", it.album); put("id", it.artistId); put("genres", JSONArray(it.genres))
        }
        artist?.let { page ->
            put("source", page.source); put("id", page.id)
            // Для автора из метаданных YouTube сохраняем исходный трек даже после очистки выдачи.
            page.seed?.let { put("seed", RecentSearch(it.title, song = it, image = it.cover).json()) }
        }
    }
}

private fun JSONObject.recent(): RecentSearch {
    val title = getString("title")
    val image = optString("image").ifBlank { null }
    val id = optString("id").ifBlank { null }
    val song = if (!has("song")) null else {
        val genres = getJSONArray("genres")
        Song(getString("song"), title, getString("artist"), image, getLong("duration"),
            optString("album").ifBlank { null }, id, List(genres.length()) { genres.getString(it) })
    }
    val page = if (has("source")) ArtistPage(title, getString("source"), id, optJSONObject("seed")?.recent()?.song) else null
    return RecentSearch(title, song, page, image)
}

internal class RecentSearches(private val preferences: SharedPreferences) {
    private val storageKey = "recentSearches"
    var entries by mutableStateOf(runCatching {
        val data = JSONArray(preferences.getString(storageKey, "[]"))
        List(data.length()) { data.getJSONObject(it).recent() }
    }.getOrDefault(emptyList()))
        private set

    fun record(query: String) { if (query.isNotBlank()) record(RecentSearch(query.trim())) }
    fun record(song: Song) = record(RecentSearch(song.title, song = song, image = song.cover))
    fun record(page: ArtistPage, avatar: String?) = record(RecentSearch(page.title, artist = page, image = avatar))
    fun record(entry: RecentSearch) = save((listOf(entry) + entries.filterNot { it.key == entry.key }).take(30))
    fun remove(entry: RecentSearch) = save(entries - entry)
    private fun save(next: List<RecentSearch>) {
        entries = next
        preferences.edit().putString(storageKey, JSONArray(next.map { it.json() }).toString()).apply()
    }
}

internal fun LazyListScope.recentSearches(history: RecentSearches, select: (RecentSearch) -> Unit) {
    item { SearchHeading("Недавние поиски") }
    items(history.entries, key = { it.key }) { entry ->
        Row(Modifier.fillMaxWidth().padding(horizontal = Metrics.gap).pressAction { select(entry) }
            .padding(start = Metrics.inset, top = 6.dp, bottom = 6.dp), verticalAlignment = Alignment.CenterVertically) {
            if (entry.song == null && entry.artist == null) Box(Modifier.size(Metrics.artwork), contentAlignment = Alignment.Center) {
                Icon(Icons.Rounded.History, null, tint = MaterialTheme.colorScheme.primary)
            } else Cover(entry.image, Modifier.size(Metrics.artwork), if (entry.artist != null) 64.dp else Metrics.gap)
            Column(Modifier.weight(1f).padding(horizontal = Metrics.gap)) {
                Text(entry.title, maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.titleMedium)
                (entry.song?.artist ?: entry.artist?.let { sourceName(it.source) })?.let {
                    Text(it, maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.bodyMedium,
                        color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
            }
            PlainAction("Удалить из поиска: ${entry.title}", { history.remove(entry) }) { Icon(Icons.Rounded.Close, null) }
        }
    }
}
