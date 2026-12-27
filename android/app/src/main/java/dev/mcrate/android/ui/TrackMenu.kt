package dev.mcrate.android

import android.content.ActivityNotFoundException
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Intent
import android.net.Uri
import android.os.Build
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.rounded.PlaylistAdd
import androidx.compose.material.icons.automirrored.rounded.QueueMusic
import androidx.compose.material.icons.rounded.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.launch
import uniffi.mcrate_ffi.CatalogException

private enum class MenuPage { Actions, Playlists, Name }

@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun TrackMenu(music: Music, song: Song, playlist: ULong?) {
    var page by remember(song.id) { mutableStateOf<MenuPage?>(null) }
    val focus = LocalFocusManager.current
    PlainAction("Меню трека ${song.title}", { focus.clearFocus(); page = MenuPage.Actions }) {
        Icon(Icons.Rounded.MoreVert, null)
    }
    if (page == null) return
    if (page == MenuPage.Name) {
        PlaylistName(null, { page = null }) { music.app.createPlaylist(it, song) }
        return
    }
    ModalBottomSheet(onDismissRequest = { page = null }, sheetState = rememberBottomSheetState(SheetValue.Hidden, setOf(SheetValue.Hidden, SheetValue.Expanded))) {
        Column(Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(bottom = 16.dp)) {
            Row(Modifier.padding(horizontal = 20.dp, vertical = 12.dp), verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(Metrics.gap)) {
                Cover(song.cover, Modifier.size(60.dp))
                SongLabel(song.title, song.artist.ifBlank { sourceName(song.source) }, Modifier.weight(1f))
                if (song.source != "local") OpenService(song)
            }
            HorizontalDivider()
            if (page == MenuPage.Playlists) {
                MenuItem(Icons.Rounded.Add, "Создать плейлист") { page = MenuPage.Name }
                for (list in music.library.playlists) MenuItem(Icons.AutoMirrored.Rounded.QueueMusic, list.title) {
                    list.id?.let { music.app.editPlaylist(it, song, true) }; page = null
                }
            } else {
                TrackActions(music, song, playlist, { page = null }, { page = MenuPage.Playlists })
            }
        }
    }
}

@Composable
private fun TrackActions(music: Music, song: Song, playlist: ULong?, close: () -> Unit, add: () -> Unit) {
    val open = LocalDetail.current
    val remote = song.id in music.library.cloudIds
    val liked = if (remote) song.id in music.library.localIds else song.id in music.likedIds
    val busy by music.app.offline.busy.collectAsState()
    val saved = music.library.downloaded.any { it.id == song.id }
    val label = when {
        remote && liked -> "Снять локальную отметку · лайк SoundCloud останется"
        remote -> "Добавить в любимые на устройстве"
        liked -> "Убрать из любимых"
        else -> "В любимые"
    }
    MenuItem(if (liked) Icons.Rounded.Favorite else Icons.Rounded.FavoriteBorder, label) { music.app.toggleLike(song); close() }
    MenuItem(Icons.AutoMirrored.Rounded.PlaylistAdd, "Добавить в плейлист", add)
    if (playlist != null) MenuItem(Icons.Rounded.PlaylistRemove, "Убрать из плейлиста") {
        music.app.editPlaylist(playlist, song, false); close()
    }
    when {
        song.id in busy -> LoadingRow()
        saved -> MenuItem(Icons.Rounded.DeleteOutline, "Удалить скачанную копию") { music.app.offline.remove(song); close() }
        song.source != "youtube" -> MenuItem(Icons.Rounded.Download, if (song.source == "local") "Сохранить копию" else "Скачать") {
            music.app.offline.save(song); close()
        }
    }
    ShareActions(music.app, song, close)
    if (song.artist.isNotBlank()) MenuItem(Icons.Rounded.Person, "К исполнителю") {
        open(ArtistPage(song)); close()
    }
    song.album?.let { album ->
        MenuItem(Icons.Rounded.Album, "К альбому · $album") {
            val known = music.library.albums.firstOrNull { it.title == album && it.songs.firstOrNull()?.artist == song.artist }
            val results = music.app.search.value.tracks.filter { it.album == album && it.artist == song.artist }
            open(Detail(CollectionKind.Albums, Mix(album, listOf(song) + known?.songs.orEmpty() + results))); close()
        }
    }
}

@Composable
private fun ShareActions(app: McrateApplication, song: Song, close: () -> Unit) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var loading by remember(song.id) { mutableStateOf(false) }
    val online = song.source == "youtube" || song.source == "soundcloud"
    val document = if (song.id.startsWith("local:content://")) Uri.parse(song.id.removePrefix("local:")) else null
    if (!online && document?.authority.isNullOrBlank()) return
    if (loading) {
        LoadingRow()
        return
    }

    fun send(copy: Boolean) {
        if (loading) return
        loading = true
        scope.launch {
            try {
                if (copy) {
                    val link = app.trackLink(song.id)
                    val clipboard = context.getSystemService(ClipboardManager::class.java)
                    if (clipboard == null) app.report("Буфер обмена недоступен")
                    else {
                        clipboard.setPrimaryClip(ClipData.newPlainText(song.title, link))
                        // С Android 13 подтверждение копирования показывает сама система.
                        if (Build.VERSION.SDK_INT < 33) app.report("Ссылка скопирована")
                    }
                } else {
                    val intent = Intent(Intent.ACTION_SEND)
                    if (document != null) {
                        intent.type = "audio/*"
                        intent.putExtra(Intent.EXTRA_STREAM, document)
                        intent.clipData = ClipData.newRawUri(song.title, document)
                        intent.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
                    } else {
                        intent.type = "text/plain"
                        intent.putExtra(Intent.EXTRA_TEXT, app.trackLink(song.id))
                    }
                    context.startActivity(Intent.createChooser(intent, "Поделиться"))
                }
            } catch (_: CatalogException) {
                app.report("Не удалось получить ссылку на трек")
            } catch (_: ActivityNotFoundException) {
                app.report("Нет приложения для отправки трека")
            } catch (_: SecurityException) {
                app.report("Нет доступа для выполнения действия")
            }
            close()
        }
    }
    if (online) MenuItem(Icons.Rounded.Link, "Скопировать ссылку") { send(copy = true) }
    MenuItem(Icons.Rounded.Share, "Поделиться") { send(copy = false) }
}

@Composable
private fun MenuItem(icon: ImageVector, label: String, action: () -> Unit) {
    Row(Modifier.padding(horizontal = 8.dp).fillMaxWidth().pressAction(action = action).heightIn(min = 56.dp)
        .padding(horizontal = 16.dp, vertical = 8.dp), verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(16.dp)) {
        Icon(icon, null)
        Text(label, style = MaterialTheme.typography.titleMedium)
    }
}

@Composable
internal fun PlaylistName(initial: String?, dismiss: () -> Unit, accept: (String) -> Unit) {
    var name by remember { mutableStateOf(initial.orEmpty()) }
    AlertDialog(onDismissRequest = dismiss, title = { Text(if (initial == null) "Новый плейлист" else "Название плейлиста") },
        text = { OutlinedTextField(name, { name = it.take(120) }, singleLine = true, label = { Text("Название") }) },
        confirmButton = { TextButton(onClick = { accept(name.trim()); dismiss() }, enabled = name.isNotBlank()) { Text("Сохранить") } },
        dismissButton = { TextButton(onClick = dismiss) { Text("Отмена") } })
}
