package dev.mcrate.android

import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.rounded.QueueMusic
import androidx.compose.material.icons.rounded.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import uniffi.mcrate_ffi.AccountException
import uniffi.mcrate_ffi.CatalogException
import uniffi.mcrate_ffi.CloudList
import uniffi.mcrate_ffi.CloudProfile

internal enum class CloudKind { Likes, Lists, Following, Playlist, Artist }
internal data class CloudPage(val owner: String, val kind: CloudKind, override val title: String, val id: String = "") : Destination

/// Данные аккаунта не объединяем с локальными плейлистами и лайками: у них разные владельцы.
@Composable
internal fun CloudSections(profile: CloudProfile, open: (Destination) -> Unit) {
    fun page(kind: CloudKind, title: String) = open(CloudPage(profile.id, kind, title))
    SettingsGroup("SoundCloud · ${profile.name}",
        Setting(Icons.Rounded.Favorite, "Лайки SoundCloud", "Понравившиеся треки") { page(CloudKind.Likes, "Лайки SoundCloud") },
        Setting(Icons.AutoMirrored.Rounded.QueueMusic, "Плейлисты SoundCloud", "Мои плейлисты") { page(CloudKind.Lists, "Плейлисты SoundCloud") },
        Setting(Icons.Rounded.People, "Подписки", "Исполнители SoundCloud") { page(CloudKind.Following, "Подписки") })
}

private data class CloudContents(
    val tracks: List<Song> = emptyList(), val lists: List<CloudList> = emptyList(),
    val artists: List<CloudProfile> = emptyList(), val error: String? = null,
)

private suspend fun McrateApplication.contents(page: CloudPage) = try {
    when (page.kind) {
        CloudKind.Likes -> CloudContents(tracks = cloudLikes())
        CloudKind.Lists -> CloudContents(lists = cloudLists())
        CloudKind.Following -> CloudContents(artists = cloudFollowing())
        CloudKind.Playlist -> CloudContents(tracks = cloudPlaylist(page.id))
        CloudKind.Artist -> CloudContents(tracks = artistTracks(page.id))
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
        if (data.tracks.isEmpty() && data.artists.isEmpty() && data.lists.isEmpty()) {
            item { Text(data.error ?: "Здесь пока ничего нет", Modifier.padding(Metrics.gutter)) }
        }
        items(data.lists, key = { it.id }) { list ->
            CloudRow(list.cover, list.title, "Треков: ${list.count}") { open(CloudPage(page.owner, CloudKind.Playlist, list.title, list.id)) }
        }
        items(data.artists, key = { it.id }) { user ->
            CloudRow(user.avatar, user.name, "Популярные треки") { open(CloudPage(page.owner, CloudKind.Artist, user.name, user.id)) }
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
