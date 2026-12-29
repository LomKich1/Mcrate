package dev.mcrate.android

import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.items
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import uniffi.mcrate_ffi.AccountException
import uniffi.mcrate_ffi.CatalogException
import uniffi.mcrate_ffi.CloudProfile

internal enum class CloudKind { Following, Playlist }
internal data class CloudPage(val owner: String, val kind: CloudKind, override val title: String, val id: String = "") : Destination

private data class CloudContents(
    val tracks: List<Song> = emptyList(),
    val artists: List<CloudProfile> = emptyList(), val error: String? = null,
)

private suspend fun McrateApplication.contents(page: CloudPage) = try {
    when (page.kind) {
        CloudKind.Following -> CloudContents(artists = cloudFollowing())
        CloudKind.Playlist -> CloudContents(tracks = cloudPlaylist(page.id))
    }
} catch (e: AccountException) {
    CloudContents(error = e.description())
} catch (e: CatalogException) {
    CloudContents(error = e.userMessage())
}

@Composable
internal fun CloudLibrary(music: Music, page: CloudPage, padding: PaddingValues, open: (Destination) -> Unit, back: (() -> Unit)?) {
    val session by music.app.soundCloud.state.collectAsState()
    if (session.profile?.id != page.owner) {
        LaunchedEffect(Unit) { back?.invoke() }
        return
    }
    var refresh by remember { mutableIntStateOf(0) }
    var result by remember(page) { mutableStateOf<CloudContents?>(null) }
    var refreshing by remember(page) { mutableStateOf(false) }
    LaunchedEffect(page, refresh) {
        refreshing = true
        try { result = music.app.contents(page) } finally { refreshing = false }
    }
    val data = result
    if (data == null) {
        LoadingRow(Modifier.fillMaxSize().padding(padding))
        return
    }
    val list = androidx.compose.foundation.lazy.rememberLazyListState()
    TrackSearch(padding, list, page.kind == CloudKind.Playlist) { inset, terms ->
        val filtered = remember(data.tracks, terms) { data.tracks.matching(terms) }
        RefreshableList(inset, refreshing, { refresh++ }, list) {
        if (data.tracks.isNotEmpty() && page.kind == CloudKind.Playlist) item {
            PlaylistControls(music.app, page.title, "cloud:${page.owner}:${page.id}", data.tracks) {
                PlaylistHeart(music, Mix(page.title, data.tracks))
            }
        } else if (data.tracks.isNotEmpty()) {
            item { Button(onClick = { music.app.playList(data.tracks, 0) }, modifier = Modifier.padding(horizontal = Metrics.gutter)) { Text("Слушать") } }
            item { SharePlaylist(music.app, page.title, data.tracks) }
        }
        data.error?.let { error -> item { Text(error, Modifier.padding(Metrics.gutter)) } }
        items(data.artists, key = { it.id }) { user ->
            CloudRow(user.avatar, user.name, "Исполнитель") { open(ArtistPage(user.name, "soundcloud", user.id)) }
        }
        if (terms.isNotEmpty() && filtered.isEmpty()) noMatches()
        trackList(music, filtered, "soundcloud:${page.kind}:${page.id}")
        }
    }
}

@Composable
private fun CloudRow(cover: String?, title: String, subtitle: String, open: () -> Unit) {
    Row(Modifier.fillMaxWidth().padding(horizontal = Metrics.inset).pressAction(action = open).padding(12.dp),
        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Metrics.gap)) {
        Cover(cover, Modifier.size(Metrics.artwork))
        SongLabel(title, subtitle, Modifier.weight(1f))
        Icon(Icons.Rounded.ChevronRight, null)
    }
}
