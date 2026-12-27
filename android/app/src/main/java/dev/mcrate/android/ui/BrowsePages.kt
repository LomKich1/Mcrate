package dev.mcrate.android

import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.*
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.rounded.PlaylistPlay
import androidx.compose.material.icons.automirrored.rounded.QueueMusic
import androidx.compose.material.icons.rounded.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import uniffi.mcrate_ffi.CatalogException

internal class PageActions(val add: () -> Unit, val theme: () -> Unit, val collection: (CollectionKind?) -> Unit)

internal enum class CollectionKind(val title: String, val icon: ImageVector) {
    Likes("Любимые", Icons.Rounded.Favorite), Lists("Плейлисты", Icons.AutoMirrored.Rounded.QueueMusic),
    Albums("Альбомы", Icons.Rounded.Album), Artists("Исполнители", Icons.Rounded.Person),
    History("Недавно слушали", Icons.Rounded.History), Downloads("Скачанные", Icons.Rounded.DownloadDone),
    Local("Локальные", Icons.Rounded.FolderOpen), Queue("Очередь", Icons.AutoMirrored.Rounded.PlaylistPlay);

    fun groups(data: LibraryState) = when (this) {
        Lists -> data.playlists
        Albums -> data.albums
        Artists -> data.artists
        else -> null
    }
    fun songs(data: LibraryState, queue: List<Song>) = when (this) {
        Likes -> data.likes
        History -> data.history
        Downloads -> data.downloaded
        Local -> data.tracks
        Queue -> queue
        else -> emptyList()
    }
}

internal data class Detail(val kind: CollectionKind, val mix: Mix)
internal val LocalDetail = staticCompositionLocalOf<(Detail?) -> Unit> { {} }

@Composable
internal fun CollectionPage(
    music: Music, list: LazyListState, padding: PaddingValues, actions: PageActions, category: CollectionKind?, detail: Detail?,
) {
    val data = music.library
    val timeline by music.app.playlists.collectAsState()
    val queue = timeline?.songs.orEmpty()
    when {
        category == null -> LazyColumn(Modifier.fillMaxSize(), state = list, contentPadding = padding) {
            item { PageHeader("Коллекция", actions) }
            item {
                val rows = CollectionKind.entries.map { kind ->
                    val amount = kind.groups(data)?.size ?: kind.songs(data, queue).size
                    Setting(kind.icon, kind.title, amount.toString()) { actions.collection(kind) }
                }
                Column(Modifier.padding(horizontal = 16.dp), verticalArrangement = Arrangement.spacedBy(16.dp)) {
                    SettingsGroup("Медиатека", *rows.take(4).toTypedArray())
                    SettingsGroup("Моя музыка", *rows.drop(4).toTypedArray())
                }
            }
        }
        detail != null -> key(detail) { DetailPage(music, detail, actions, padding) }
        else -> key(category) {
            val groups = category.groups(data)
            val open = LocalDetail.current
            var create by remember { mutableStateOf(false) }
            if (create) PlaylistName(null, { create = false }) { music.app.createPlaylist(it, null) }
            LazyColumn(Modifier.fillMaxSize(), contentPadding = padding) {
                item { PageHeader(category.title, actions, back = { actions.collection(null) }) }
                if (category == CollectionKind.Local) item { LibraryAction("Выбрать аудиофайлы", actions.add) }
                if (category == CollectionKind.Lists) item { LibraryAction("Создать плейлист") { create = true } }
                if (groups != null) {
                    itemsIndexed(groups) { i, group -> GroupCard(group, i, groups.size) { open(Detail(category, group)) } }
                    if (groups.isEmpty()) item { EmptyLibrary(category) }
                } else {
                    val songs = category.songs(data, queue)
                    if (songs.isEmpty()) item { EmptyLibrary(category) }
                    else trackList(music, songs, category.name)
                }
            }
        }
    }
}

@Composable
private fun LibraryAction(label: String, action: () -> Unit) {
    FilledTonalButton(onClick = action, modifier = Modifier.padding(horizontal = 16.dp, vertical = 8.dp).fillMaxWidth()) {
        Text(label)
    }
}

@Composable
private fun EmptyLibrary(category: CollectionKind) {
    val text = when (category) {
        CollectionKind.Local -> "Добавьте аудиофайлы с устройства"
        CollectionKind.Albums -> "Здесь появятся альбомы из метаданных треков"
        CollectionKind.Artists -> "Здесь появятся исполнители из медиатеки"
        CollectionKind.Lists -> "Добавить трек в плейлист можно через меню ⋯"
        CollectionKind.Downloads -> "Выберите «Скачать» в меню трека"
        CollectionKind.Likes -> "Отметьте понравившийся трек в меню ⋯"
        else -> "Запустите трек, чтобы он появился здесь"
    }
    Text(text, Modifier.padding(Metrics.gutter), color = MaterialTheme.colorScheme.onSurfaceVariant)
}

@Composable
private fun GroupCard(mix: Mix, index: Int, count: Int, open: () -> Unit) {
    val top = if (index == 0) 22.dp else 4.dp
    val bottom = if (index == count - 1) 22.dp else 4.dp
    Card(onClick = open, shape = androidx.compose.foundation.shape.RoundedCornerShape(top, top, bottom, bottom),
        modifier = Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 1.dp)) {
        Row(Modifier.padding(12.dp), verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(12.dp)) {
            Cover(mix.songs.firstOrNull()?.cover, Modifier.size(Metrics.artwork))
            SongLabel(mix.title, "Треков: ${mix.songs.size}", Modifier.weight(1f))
            Icon(Icons.Rounded.ChevronRight, null)
        }
    }
}

@Composable
private fun DetailPage(music: Music, detail: Detail, actions: PageActions, padding: PaddingValues) {
    val back = LocalDetail.current
    val id = detail.mix.id
    val mix = music.library.playlists.firstOrNull { id != null && it.id == id } ?: detail.mix
    val artistId = if (detail.kind == CollectionKind.Artists) mix.songs.firstOrNull { it.source == "soundcloud" }?.artistId else null
    var editing by remember { mutableStateOf(false) }
    var deleting by remember { mutableStateOf(false) }
    var extra by remember { mutableStateOf(emptyList<Song>()) }
    var busy by remember { mutableStateOf(artistId != null) }
    LaunchedEffect(artistId) {
        if (artistId != null) try { extra = music.app.artistTracks(artistId) }
        catch (_: CatalogException) { music.app.report("Не удалось получить треки автора из SoundCloud") }
        finally { busy = false }
    }
    if (editing && id != null) PlaylistName(mix.title, { editing = false }) { music.app.renamePlaylist(id, it) }
    if (deleting && id != null) AlertDialog(onDismissRequest = { deleting = false }, title = { Text("Удалить «${mix.title}»?") },
        text = { Text("Сами треки останутся в медиатеке.") },
        confirmButton = { TextButton(onClick = { music.app.deletePlaylist(id); back(null) }) { Text("Удалить") } },
        dismissButton = { TextButton(onClick = { deleting = false }) { Text("Отмена") } })
    val tracks = remember(mix, extra) { (mix.songs + extra).distinctBy { it.id } }
    LazyColumn(Modifier.fillMaxSize(), contentPadding = padding) {
        item { PageHeader(detail.kind.title, actions, back = { back(null) }) }
        item {
            Row(Modifier.fillMaxWidth().padding(Metrics.gutter), verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(Metrics.gap)) {
                Cover(tracks.firstOrNull()?.cover, Modifier.size(96.dp), if (artistId != null) 48.dp else 18.dp)
                Column(Modifier.weight(1f)) {
                    Text(mix.title, style = MaterialTheme.typography.titleLarge, fontWeight = FontWeight.Bold)
                    if (detail.kind == CollectionKind.Albums) Text(tracks.firstOrNull()?.artist.orEmpty())
                    if (tracks.isNotEmpty()) Button(onClick = { music.app.playList(tracks, 0) }) { Text("Слушать") }
                }
            }
        }
        if (id != null) item {
            Row(Modifier.padding(horizontal = 16.dp)) {
                TextButton(onClick = { editing = true }) { Text("Переименовать") }
                TextButton(onClick = { deleting = true }) { Text("Удалить") }
            }
        }
        if (busy) item { LinearProgressIndicator(Modifier.fillMaxWidth()) }
        if (tracks.isEmpty()) item { EmptyLibrary(detail.kind) }
        trackList(music, tracks, detail.kind.name, id)
    }
}
