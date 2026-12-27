package dev.mcrate.android

import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import uniffi.mcrate_ffi.CatalogException

@Composable
internal fun DiscoveryPage(music: Music, route: Destination, padding: PaddingValues, open: (Destination) -> Unit) {
    val groups = when (route) {
        Destination.Feed.Picks -> music.library.picks
        Destination.Feed.Mixes -> music.library.mixes.drop(1)
        else -> null
    }
    if (groups != null) {
        LazyColumn(Modifier.fillMaxSize(), contentPadding = padding) {
            if (groups.isEmpty()) item { Text("Слушайте музыку, чтобы здесь появились рекомендации", Modifier.padding(Metrics.gutter)) }
            itemsIndexed(groups) { i, mix -> GroupCard(mix, i, groups.size) { open(Destination.Selection(mix)) } }
        }
        return
    }
    var attempt by remember { mutableIntStateOf(0) }
    val state by produceState(SearchState(loading = true), route, attempt) {
        value = SearchState(loading = true)
        value = try {
            val songs = when (route) {
                is Destination.Selection -> route.mix.songs
                is Destination.Genre -> music.app.discover(route.title)
                Destination.Feed.Daily, Destination.Feed.Weekly -> music.app.dropTracks(route == Destination.Feed.Weekly)
                else -> error("Неизвестная подборка")
            }
            SearchState(tracks = songs)
        } catch (e: CatalogException) { SearchState(error = e.userMessage()) }
    }
    val songs = state.tracks
    LazyColumn(Modifier.fillMaxSize(), contentPadding = padding) {
        when (route) {
            Destination.Feed.Daily -> item { Text("По тому, что вы слушали сегодня", Modifier.padding(Metrics.gutter)) }
            Destination.Feed.Weekly -> item { Text("По прослушиваниям за семь дней · обновление по понедельникам", Modifier.padding(Metrics.gutter)) }
            else -> Unit
        }
        when {
            state.loading -> item { LinearProgressIndicator(Modifier.fillMaxWidth()) }
            songs.isEmpty() -> item {
                val hint = if (route is Destination.Genre) "Нет треков" else "Сначала послушайте музыку в Mcrate"
                Column(Modifier.padding(Metrics.gutter)) {
                    Text(state.error ?: hint)
                    TextButton(onClick = { attempt++ }) { Text("Повторить") }
                }
            }
            else -> {
                item { Button(onClick = { music.app.playList(songs, 0) }, modifier = Modifier.padding(Metrics.gutter)) { Text("Слушать") } }
                trackList(music, songs, route.title)
            }
        }
    }
}
