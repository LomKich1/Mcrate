package dev.mcrate.android

import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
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
    val result by produceState<CloudContents?>(null, page, refresh) {
        value = null
        value = music.app.contents(page)
    }
    val data = result
    LazyColumn(Modifier.fillMaxSize(), contentPadding = padding) {
        if (data == null) {
            item { LinearProgressIndicator(Modifier.fillMaxWidth()) }
            return@LazyColumn
        }
        item {
            Row(Modifier.fillMaxWidth().padding(horizontal = Metrics.gutter), verticalAlignment = Alignment.CenterVertically) {
                if (data.tracks.isNotEmpty()) Button(onClick = { music.app.playList(data.tracks, 0) }) { Text("Слушать") }
                Spacer(Modifier.weight(1f))
                PlainAction("Обновить SoundCloud", { refresh++ }) { Icon(Icons.Rounded.Refresh, null) }
            }
        }
        if (data.tracks.isEmpty() && data.artists.isEmpty()) {
            item { Text(data.error ?: "Здесь пока ничего нет", Modifier.padding(Metrics.gutter)) }
        }
        items(data.artists, key = { it.id }) { user ->
            CloudRow(user.avatar, user.name, "Исполнитель") { open(ArtistPage(user.name, "soundcloud", user.id)) }
        }
        trackList(music, data.tracks, "soundcloud:${page.kind}:${page.id}")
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
