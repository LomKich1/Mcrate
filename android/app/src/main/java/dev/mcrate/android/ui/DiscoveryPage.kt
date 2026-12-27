package dev.mcrate.android

import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import uniffi.mcrate_ffi.CatalogException

@Composable
internal fun DiscoveryPage(music: Music, route: Destination, padding: PaddingValues) {
    var attempt by remember { mutableIntStateOf(0) }
    val state by produceState(SearchState(loading = true), route, attempt) {
        value = SearchState(loading = true)
        value = try {
            val songs = when (route) {
                is Destination.Selection -> route.mix.songs
                is ArtistReleasePage -> music.app.releaseTracks(route.id)
                Destination.Feed.Daily, Destination.Feed.Weekly -> music.app.dropTracks(route == Destination.Feed.Weekly)
                else -> error("Неизвестная подборка")
            }
            SearchState(tracks = songs)
        } catch (e: CatalogException) { SearchState(error = e.userMessage()) }
    }
    val songs = state.tracks
    LazyColumn(Modifier.fillMaxSize(), contentPadding = padding) {
        when {
            state.loading -> item { LoadingRow(Modifier.fillParentMaxSize()) }
            state.error != null -> item {
                Column(Modifier.padding(Metrics.gutter)) {
                    Text(state.error.orEmpty())
                    TextButton(onClick = { attempt++ }) { Text("Повторить") }
                }
            }
            songs.isEmpty() -> item { Text("Нет доступных треков", Modifier.padding(Metrics.gutter)) }
            else -> {
                item { FeedEntry {
                    Row(Modifier.padding(Metrics.gutter), horizontalArrangement = Arrangement.spacedBy(Metrics.gutter)) {
                        Cover(songs.firstNotNullOfOrNull { it.cover }, Modifier.size(Metrics.artwork * 2))
                        Column(verticalArrangement = Arrangement.spacedBy(Metrics.gap)) {
                            Text("Треков: ${songs.size}", style = MaterialTheme.typography.titleMedium)
                            Button(onClick = { music.app.playList(songs, 0) }) { Text("Слушать") }
                        }
                    }
                } }
                item { SharePlaylist(music.app, route.title, songs) }
                trackList(music, songs, route.title)
            }
        }
    }
}
