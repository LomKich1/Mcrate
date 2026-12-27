package dev.mcrate.android

import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts.OpenDocumentTree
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

internal class PageActions(val add: () -> Unit, val theme: () -> Unit, val open: (Destination) -> Unit)

internal enum class CollectionKind(val title: String, val icon: ImageVector) {
    Likes("Любимые", Icons.Rounded.Favorite), Lists("Плейлисты", Icons.AutoMirrored.Rounded.QueueMusic),
    Albums("Альбомы", Icons.Rounded.Album),
    History("Недавно слушали", Icons.Rounded.History), Downloads("Скачанные", Icons.Rounded.DownloadDone),
    Local("Локальные", Icons.Rounded.FolderOpen), Queue("Очередь", Icons.AutoMirrored.Rounded.PlaylistPlay);

    fun groups(data: LibraryState) = when (this) {
        Lists -> data.playlists
        Albums -> data.albums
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

internal data class Detail(val kind: CollectionKind, val mix: Mix) : Destination { override val title = kind.title }
internal val LocalDetail = staticCompositionLocalOf<(Destination?) -> Unit> { {} }

@Composable
internal fun CollectionPage(
    music: Music, list: LazyListState, padding: PaddingValues, actions: PageActions, category: CollectionKind? = null,
) {
    val data = music.library
    val timeline by music.app.playlists.collectAsState()
    val queue = timeline?.songs.orEmpty()
    val cloud by music.app.soundCloud.state.collectAsState()
    when {
        category == null -> LazyColumn(Modifier.fillMaxSize(), state = list, contentPadding = padding) {
            item {
                val rows = CollectionKind.entries.map { kind ->
                    val amount = if (kind == CollectionKind.Lists) data.playlists.size + data.cloud.lists.size
                        else kind.groups(data)?.size ?: kind.songs(data, queue).size
                    Setting(kind.icon, kind.title, amount.toString()) { actions.open(Destination.Category(kind)) }
                }
                Column(Modifier.padding(horizontal = 16.dp), verticalArrangement = Arrangement.spacedBy(16.dp)) {
                    val split = CollectionKind.History.ordinal
                    SettingsGroup("Медиатека", *rows.take(split).toTypedArray())
                    val personal = rows.drop(split).toMutableList()
                    cloud.profile?.let { profile ->
                        personal.add(Setting(Icons.Rounded.People, "Подписки", "SoundCloud") {
                            actions.open(CloudPage(profile.id, CloudKind.Following, "Подписки"))
                        })
                    }
                    SettingsGroup("Моя музыка", *personal.toTypedArray())
                }
            }
        }
        else -> key(category) {
            val groups = category.groups(data)
            val open = LocalDetail.current
            val linked = category == CollectionKind.Likes || category == CollectionKind.Lists
            val remote = if (category == CollectionKind.Lists) data.cloud.lists else emptyList()
            val waiting = linked && data.cloud.refreshing
            var create by remember { mutableStateOf(false) }
            if (create) PlaylistName(null, { create = false }) { music.app.createPlaylist(it, null) }
            LazyColumn(Modifier.fillMaxSize(), state = list, contentPadding = padding) {
                if (category == CollectionKind.Local) item { LocalImport(music.app, actions.add) }
                if (category == CollectionKind.Lists) item {
                    LibraryAction("Создать плейлист") { create = true }
                    LibraryAction("Импорт треков") { actions.open(Destination.Import) }
                }
                if (linked && data.cloud.owner != null) item {
                    val error = if (category == CollectionKind.Likes) data.cloud.likesError else data.cloud.listsError
                    CollectionRefresh(waiting || cloud.busy, error ?: cloud.message, music.app.soundCloud::updateCollection,
                        cloud.profile != null || cloud.saved)
                }
                if (groups != null) {
                    val total = groups.size + remote.size
                    itemsIndexed(groups, key = { i, group -> "local:${group.id ?: i}" }) { i, group ->
                        GroupCard(group, i, total) { open(Detail(category, group)) }
                    }
                    itemsIndexed(remote, key = { _, group -> "cloud:${group.id}" }) { i, group ->
                        GroupRow(group.title, "SoundCloud · Треков: ${group.count}", group.cover, groups.size + i, total) {
                            data.cloud.owner?.let { open(CloudPage(it, CloudKind.Playlist, group.title, group.id)) }
                        }
                    }
                    if (total == 0 && !waiting) item { EmptyLibrary(category) }
                } else {
                    val songs = category.songs(data, queue)
                    if (songs.isEmpty() && !waiting) item { EmptyLibrary(category) }
                    else trackList(music, songs, category.name)
                }
            }
        }
    }
}

@Composable
private fun LocalImport(app: McrateApplication, files: () -> Unit) {
    val scanning by app.importing.collectAsState()
    val folder = rememberLauncherForActivityResult(OpenDocumentTree()) { uri -> uri?.let(app::importFolder) }
    if (scanning) {
        Column(Modifier.padding(Metrics.gutter), verticalArrangement = Arrangement.spacedBy(Metrics.gap)) {
            Text("Поиск аудиофайлов в папке…")
            LinearProgressIndicator(Modifier.fillMaxWidth())
        }
    } else {
        LibraryAction("Выбрать аудиофайлы", files)
        LibraryAction("Выбрать папку") { folder.launch(null) }
    }
}

@Composable
private fun CollectionRefresh(busy: Boolean, error: String?, refresh: () -> Unit, connected: Boolean) {
    if (busy || connected || error != null) Row(Modifier.fillMaxWidth().heightIn(min = Metrics.touch).padding(horizontal = Metrics.gutter),
        verticalAlignment = Alignment.CenterVertically) {
        Text(error.orEmpty(), Modifier.weight(1f), style = MaterialTheme.typography.bodySmall)
        if (busy) Box(Modifier.size(Metrics.touch), contentAlignment = Alignment.Center) {
            CircularProgressIndicator(Modifier.size(20.dp), strokeWidth = 2.dp)
        } else if (connected) PlainAction("Обновить SoundCloud", refresh) { Icon(Icons.Rounded.Refresh, null) }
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
        CollectionKind.Lists -> "Добавить трек в плейлист можно через меню ⋯"
        CollectionKind.Downloads -> "Выберите «Скачать» в меню трека"
        CollectionKind.Likes -> "Отметьте понравившийся трек в меню ⋯"
        else -> "Запустите трек, чтобы он появился здесь"
    }
    Text(text, Modifier.padding(Metrics.gutter), color = MaterialTheme.colorScheme.onSurfaceVariant)
}

@Composable
internal fun GroupCard(mix: Mix, index: Int, count: Int, open: () -> Unit) =
    GroupRow(mix.title, "Треков: ${mix.songs.size}", mix.songs.firstOrNull()?.cover, index, count, open)

@Composable
private fun GroupRow(title: String, subtitle: String, cover: String?, index: Int, count: Int, open: () -> Unit) {
    val top = if (index == 0) 22.dp else 4.dp
    val bottom = if (index == count - 1) 22.dp else 4.dp
    Card(onClick = open, shape = androidx.compose.foundation.shape.RoundedCornerShape(top, top, bottom, bottom),
        modifier = Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 1.dp)) {
        Row(Modifier.padding(12.dp), verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(12.dp)) {
            Cover(cover, Modifier.size(Metrics.artwork))
            SongLabel(title, subtitle, Modifier.weight(1f))
            Icon(Icons.Rounded.ChevronRight, null)
        }
    }
}

@Composable
internal fun DetailPage(music: Music, detail: Detail, padding: PaddingValues) {
    val back = LocalDetail.current
    val id = detail.mix.id
    val mix = music.library.playlists.firstOrNull { id != null && it.id == id } ?: detail.mix
    var editing by remember { mutableStateOf(false) }
    var deleting by remember { mutableStateOf(false) }
    if (editing && id != null) PlaylistName(mix.title, { editing = false }) { music.app.renamePlaylist(id, it) }
    if (deleting && id != null) AlertDialog(onDismissRequest = { deleting = false }, title = { Text("Удалить «${mix.title}»?") },
        text = { Text("Сами треки останутся в медиатеке.") },
        confirmButton = { TextButton(onClick = { music.app.deletePlaylist(id); back(null) }) { Text("Удалить") } },
        dismissButton = { TextButton(onClick = { deleting = false }) { Text("Отмена") } })
    val tracks = remember(mix) { mix.songs.distinctBy { it.id } }
    LazyColumn(Modifier.fillMaxSize(), contentPadding = padding) {
        item {
            Row(Modifier.fillMaxWidth().padding(Metrics.gutter), verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(Metrics.gap)) {
                Cover(tracks.firstOrNull()?.cover, Modifier.size(96.dp), 18.dp)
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
        if (tracks.isEmpty()) item { EmptyLibrary(detail.kind) }
        trackList(music, tracks, detail.kind.name, id)
    }
}
