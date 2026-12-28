package dev.mcrate.android

import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts.OpenDocumentTree
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.*
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.rounded.QueueMusic
import androidx.compose.material.icons.rounded.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.launch

internal class PageActions(val add: () -> Unit, val theme: () -> Unit, val open: (Destination) -> Unit)

internal enum class CollectionKind(val title: String, val icon: ImageVector) {
    Likes("Любимые", Icons.Rounded.Favorite), Lists("Плейлисты", Icons.AutoMirrored.Rounded.QueueMusic),
    Albums("Альбомы", Icons.Rounded.Album),
    History("Недавно слушали", Icons.Rounded.History), Downloads("Скачанные", Icons.Rounded.DownloadDone),
    Local("Локальные", Icons.Rounded.FolderOpen);

    fun groups(data: LibraryState) = when (this) {
        Lists -> data.playlists
        Albums -> data.albums
        else -> null
    }
    fun songs(data: LibraryState) = when (this) {
        Likes -> data.likes
        History -> data.history
        Downloads -> data.downloaded
        Local -> data.tracks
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
    val cloud by music.app.soundCloud.state.collectAsState()
    when {
        category == null -> LazyColumn(Modifier.fillMaxSize(), state = list, contentPadding = padding) {
            item {
                val sections = CollectionKind.entries.filterNot { it == CollectionKind.Albums }
                val rows = sections.map { kind ->
                    val amount = if (kind == CollectionKind.Lists) data.playlists.size + data.cloud.lists.size
                        else kind.songs(data).size
                    Setting(kind.icon, kind.title, amount.toString()) { actions.open(Destination.Category(kind)) }
                }
                Column(Modifier.padding(horizontal = 16.dp), verticalArrangement = Arrangement.spacedBy(16.dp)) {
                    val split = sections.indexOf(CollectionKind.History)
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
            val scope = rememberCoroutineScope()
            var reloading by remember { mutableStateOf(false) }
            val waiting = linked && (reloading || data.cloud.refreshing || cloud.busy)
            val refresh: (() -> Unit)? = if (!linked) null else ({
                if (!waiting) scope.launch {
                    reloading = true
                    try {
                        music.app.soundCloud.updateCollection()
                        music.app.reloadLibrary()
                    } finally { reloading = false }
                }
            })
            var create by remember { mutableStateOf(false) }
            if (create) PlaylistName(null, { create = false }) { music.app.createPlaylist(it, null) }
            val likes = if (category == CollectionKind.Likes) rememberLikeMotion(data.likes) else null
            RefreshableList(padding, waiting, refresh, list) {
                if (category == CollectionKind.Local) item { LocalImport(music.app, actions.add) }
                if (category == CollectionKind.Lists) item {
                    LibraryAction("Создать плейлист") { create = true }
                    LibraryAction("Импорт треков") { actions.open(Destination.Import) }
                    OpenPlaylist()
                }
                if (linked && data.cloud.owner != null) item {
                    val error = if (category == CollectionKind.Likes) data.cloud.likesError else data.cloud.listsError
                    if (!waiting) (error ?: cloud.message)?.let { Text(it, Modifier.padding(Metrics.gutter)) }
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
                } else {
                    val queue = category.songs(data)
                    // При снятии последнего лайка не сдвигаем карточку до снимка.
                    val songs = if (queue.isEmpty() && likes != null && likes.dust == null) likes.rows else queue
                    if (songs.isNotEmpty()) item { SharePlaylist(music.app, category.title, songs) }
                    if (category == CollectionKind.Likes && songs.isNotEmpty()) item {
                        DownloadAll(music.app.offline, "likes:${data.cloud.owner}", songs)
                    }
                    trackList(music, queue, category.name, likes = likes)
                }
            }
            likes?.dust?.let { LikeParticles(it) }
        }
    }
}

@Composable
internal fun DownloadAll(offline: OfflineTracks, key: String, songs: List<Song>) {
    val batch by offline.batch.collectAsState()
    val active = batch?.takeIf { it.key == key }
    Row(Modifier.padding(horizontal = Metrics.gutter, vertical = 6.dp), verticalAlignment = Alignment.CenterVertically) {
        val enabled = batch == null || active?.stopping == false
        val action = { if (active != null) offline.cancelBatch() else offline.saveAll(key, songs) }
        FilledTonalIconButton(onClick = action, enabled = enabled) {
            if (active == null) Icon(Icons.Rounded.Download, "Скачать все")
            else Box(contentAlignment = Alignment.Center) {
                CircularProgressIndicator(progress = { active.done.toFloat() / active.total },
                    modifier = Modifier.size(30.dp), strokeWidth = 2.dp, trackColor = LocalContentColor.current.copy(alpha = .2f))
                Icon(Icons.Rounded.Close, "Отменить скачивание", Modifier.size(18.dp))
            }
        }
        Text(when {
            active?.stopping == true -> "Остановка…"
            active != null -> "Обработано: ${active.done} из ${active.total}"
            batch != null -> "Загружается другой список"
            else -> "Скачать все"
        }, Modifier.clickable(enabled = enabled, onClick = action).padding(8.dp), style = MaterialTheme.typography.labelLarge)
    }
}

@Composable
private fun LocalImport(app: McrateApplication, files: () -> Unit) {
    val scanning by app.importing.collectAsState()
    val folder = rememberLauncherForActivityResult(OpenDocumentTree()) { uri -> uri?.let(app::importFolder) }
    if (scanning) {
        Column(Modifier.padding(Metrics.gutter), verticalArrangement = Arrangement.spacedBy(Metrics.gap)) {
            LoadingRow()
        }
    } else {
        LibraryAction("Выбрать аудиофайлы", files)
        LibraryAction("Выбрать папку") { folder.launch(null) }
    }
}

@Composable
private fun LibraryAction(label: String, action: () -> Unit) {
    FilledTonalButton(onClick = action, modifier = Modifier.padding(horizontal = 16.dp, vertical = 8.dp).fillMaxWidth()) {
        Text(label)
    }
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
    val songs = remember(mix) { mix.songs.distinctBy { it.id } }
    val list = rememberLazyListState()
    val order = if (id != null) rememberOrder(list, detail.kind.name, songs, id, music.app) else null
    val tracks = order?.rows ?: songs
    LazyColumn(Modifier.fillMaxSize(), state = list, contentPadding = padding) {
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
        if (tracks.isNotEmpty()) item { SharePlaylist(music.app, mix.title, tracks) }
        if (detail.kind == CollectionKind.Lists && tracks.isNotEmpty()) item {
            DownloadAll(music.app.offline, "playlist:$id", tracks)
        }
        if (id != null) item {
            Row(Modifier.padding(horizontal = 16.dp)) {
                if (order?.editing == true) {
                    TextButton(onClick = { order.editing = false }) { Text("Готово") }
                } else {
                    TextButton(onClick = { editing = true }) { Text("Переименовать") }
                    TextButton(onClick = { deleting = true }) { Text("Удалить") }
                }
            }
        }
        trackList(music, tracks, detail.kind.name, id, order = order)
    }
}
