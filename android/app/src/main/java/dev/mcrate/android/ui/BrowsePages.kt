package dev.mcrate.android

import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts.OpenDocumentTree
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
                        else kind.songs(data).size + if (kind == CollectionKind.Likes) data.favoritePlaylists.size else 0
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
            val open = LocalDetail.current
            val linked = category == CollectionKind.Likes || category == CollectionKind.Lists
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
            TrackSearch(padding, list, category != CollectionKind.Albums, category == CollectionKind.Lists) { inset, terms ->
                val groups = category.groups(data)?.filter { it.title.matchesTerms(terms) }
                val remote = if (category == CollectionKind.Lists) data.cloud.lists.filter { it.title.matchesTerms(terms) } else emptyList()
                val all = category.songs(data)
                val filtered = remember(all, terms) { all.matching(terms) }
                val favorites = if (category == CollectionKind.Likes) data.playlists.filter {
                    it.id in data.favoritePlaylists && it.title.matchesTerms(terms)
                } else emptyList()
                RefreshableList(inset, waiting, refresh, list) {
                if (category == CollectionKind.Local) item { LocalImport(music.app, actions.add) }
                if (category == CollectionKind.Lists) item {
                    PlaylistActions({ actions.open(Destination.Import) }, { create = true })
                }
                if (linked && data.cloud.owner != null) item {
                    val error = if (category == CollectionKind.Likes) data.cloud.likesError else data.cloud.listsError
                    if (!waiting) (error ?: cloud.message)?.let { Text(it, Modifier.padding(Metrics.gutter)) }
                }
                if (groups != null) {
                    val total = groups.size + remote.size
                    if (terms.isNotEmpty() && total == 0) noMatches()
                    itemsIndexed(groups, key = { i, group -> "local:${group.id ?: i}" }) { i, group ->
                        GroupCard(group, i, total) { open(Detail(category, group)) }
                    }
                    itemsIndexed(remote, key = { _, group -> "cloud:${group.id}" }) { i, group ->
                        GroupRow(group.title, "SoundCloud · Треков: ${group.count}", group.cover, groups.size + i, total) {
                            data.cloud.owner?.let { open(CloudPage(it, CloudKind.Playlist, group.title, group.id)) }
                        }
                    }
                } else {
                    val queue = all
                    // При снятии последнего лайка не сдвигаем карточку до снимка.
                    val songs = if (queue.isEmpty() && likes != null && likes.dust == null) likes.rows else queue
                    if (songs.isNotEmpty()) item {
                        if (category == CollectionKind.Likes) PlaylistControls(music.app, category.title, "likes", songs)
                        else SharePlaylist(music.app, category.title, songs)
                    }
                    if (favorites.isNotEmpty()) {
                        itemsIndexed(favorites, key = { _, mix -> "favorite-list:${mix.id}" }) { index, mix ->
                            GroupCard(mix, index, favorites.size) { open(Detail(CollectionKind.Lists, mix)) }
                        }
                    }
                    if (terms.isNotEmpty() && filtered.isEmpty() && favorites.isEmpty()) noMatches()
                    trackList(music, filtered, category.name, likes = likes.takeIf { terms.isEmpty() })
                }
                }
            }
            likes?.dust?.let { LikeParticles(it) }
        }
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
    PressTonalButton(onClick = action, modifier = Modifier.padding(horizontal = 16.dp, vertical = 8.dp).fillMaxWidth()) {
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
    MaterialPress(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 1.dp)) { pressed, source ->
        Card(onClick = open, modifier = pressed, interactionSource = source,
            shape = androidx.compose.foundation.shape.RoundedCornerShape(top, top, bottom, bottom)) {
            Row(Modifier.padding(12.dp), verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                Cover(cover, Modifier.size(Metrics.artwork))
                SongLabel(title, subtitle, Modifier.weight(1f))
                Icon(Icons.Rounded.ChevronRight, null)
            }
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
        confirmButton = { PressTextButton(onClick = { music.app.deletePlaylist(id); back(null) }) { Text("Удалить") } },
        dismissButton = { PressTextButton(onClick = { deleting = false }) { Text("Отмена") } })
    val songs = remember(mix) { mix.songs.distinctBy { it.id } }
    val list = rememberLazyListState()
    val order = if (id != null) rememberOrder(list, detail.kind.name, songs, id, music.app) else null
    val tracks = order?.rows ?: songs
    TrackSearch(padding, list, detail.kind == CollectionKind.Lists && order?.editing != true) { inset, terms ->
        val filtered = remember(tracks, terms) { tracks.matching(terms) }
        LazyColumn(Modifier.fillMaxSize(), state = list, contentPadding = inset) {
        item {
            Row(Modifier.fillMaxWidth().padding(Metrics.gutter), verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(Metrics.gap)) {
                Cover(tracks.firstOrNull()?.cover, Modifier.size(96.dp), 18.dp)
                Column(Modifier.weight(1f)) {
                    Text(mix.title, style = MaterialTheme.typography.titleLarge, fontWeight = FontWeight.Bold)
                    if (detail.kind == CollectionKind.Albums) Text(tracks.firstOrNull()?.artist.orEmpty())
                    if (detail.kind == CollectionKind.Lists) Text("Треков: ${tracks.size}")
                    else if (tracks.isNotEmpty()) Button(onClick = { music.app.playList(tracks, 0) }) { Text("Слушать") }
                }
            }
        }
        if (detail.kind == CollectionKind.Lists) item {
            PlaylistControls(music.app, mix.title, "playlist:$id", tracks) {
                if (order?.editing == true) PressTextButton(onClick = { order.editing = false }) { Text("Готово") }
                else if (id != null) {
                    PlaylistHeart(music, mix)
                    PlaylistMenu({ editing = true }, { deleting = true })
                }
            }
        } else if (tracks.isNotEmpty()) item { SharePlaylist(music.app, mix.title, tracks) }
        if (terms.isNotEmpty() && filtered.isEmpty()) noMatches()
        trackList(music, filtered, detail.kind.name, id, order = order.takeIf { terms.isEmpty() })
        }
    }
}
