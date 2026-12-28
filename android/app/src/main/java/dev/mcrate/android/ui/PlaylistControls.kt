package dev.mcrate.android

import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.grid.*
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.unit.dp

@Composable
internal fun PlaylistActions(import: () -> Unit, create: () -> Unit) {
    Row(Modifier.fillMaxWidth().padding(horizontal = Metrics.gutter, vertical = 14.dp),
        horizontalArrangement = Arrangement.spacedBy(10.dp)) {
        for ((label, icon, action) in listOf(Triple("Импорт", Icons.Rounded.FileDownload, import),
            Triple("Создать новый", Icons.Rounded.Add, create))) {
            MaterialPress(Modifier.weight(1f).heightIn(min = 52.dp)) { pressed, source ->
                FilledTonalButton(onClick = action, modifier = pressed, interactionSource = source,
                    shape = RoundedCornerShape(15.dp), contentPadding = PaddingValues(6.dp)) {
                    Icon(icon, null)
                    Spacer(Modifier.width(6.dp))
                    Text(label)
                }
            }
        }
    }
}

internal enum class ImportSource(override val title: String, val hint: String, val color: Color, val service: String? = null) : Destination {
    Spotify("Spotify", "Exportify · CSV", Color(0xff12683c)),
    SoundCloud("SoundCloud", "TuneMyMusic · CSV", Color(0xffad420a), "soundcloud"),
    Youtube("YouTube Music", "TuneMyMusic · CSV", Color(0xffb32135), "youtube-music"),
    Vk("VK Музыка", "Ссылка", Color(0xff145ab9), "vk"),
    Yandex("Яндекс Музыка", "TuneMyMusic · CSV", Color(0xffa23b12), "yandex"),
    Deezer("Deezer", "TuneMyMusic · CSV", Color(0xff7525be), "deezer"),
    Apple("Apple Music", "TuneMyMusic · CSV", Color(0xffb12658)),
    Tidal("TIDAL", "TuneMyMusic · CSV", Color(0xff34353b)),
    Amazon("Amazon Music", "TuneMyMusic · CSV", Color(0xff164c73)),
    File("CSV и другие файлы", "TSV · TXT · M3U · M3U8", Color(0xff40506c)),
    Mcrate("Mcrate", "Плейлист JSON", Color(0xff006963)),
}

@Composable
internal fun ImportSources(padding: PaddingValues, open: (Destination) -> Unit) {
    val pick = rememberPlaylistPicker()
    val context = androidx.compose.ui.platform.LocalContext.current
    LazyVerticalGrid(GridCells.Fixed(2), Modifier.fillMaxSize().padding(horizontal = Metrics.gutter),
        contentPadding = padding, horizontalArrangement = Arrangement.spacedBy(Metrics.gap),
        verticalArrangement = Arrangement.spacedBy(Metrics.gap)) {
        item(span = { GridItemSpan(maxLineSpan) }) { SectionTitle("Выберите источник") }
        item(span = { GridItemSpan(maxLineSpan) }) {
            Text("Карточки Exportify и TuneMyMusic открывают сторонний сайт. После экспорта вернитесь и выберите CSV.",
                style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
        items(listOf(ImportSource.File, ImportSource.Mcrate) + ImportSource.entries.filter { it != ImportSource.File && it != ImportSource.Mcrate }) { source ->
            MaterialPress { pressed, input ->
                Surface(modifier = pressed, interactionSource = input, onClick = {
                    if (source == ImportSource.Mcrate) pick() else {
                        open(source)
                        source.exportUrl()?.let { context.launchExport(it) }
                    }
                },
                    color = source.color, contentColor = Color.White, shape = RoundedCornerShape(20.dp)) {
                    Column(Modifier.heightIn(min = 126.dp).padding(14.dp), verticalArrangement = Arrangement.Center) {
                        val icon = when (source) {
                            ImportSource.Mcrate -> Icons.Rounded.LibraryMusic
                            ImportSource.File -> Icons.Rounded.Description
                            ImportSource.Spotify -> Icons.Rounded.GraphicEq
                            else -> Icons.Rounded.Link
                        }
                        Icon(icon, null)
                        Spacer(Modifier.height(12.dp))
                        Text(source.title, style = MaterialTheme.typography.titleMedium)
                        Text(source.hint, style = MaterialTheme.typography.labelMedium, color = Color.White.copy(alpha = .9f))
                        if (source.service != null && source != ImportSource.Vk) {
                            MaterialPress { link, linkInput ->
                                TextButton(onClick = { open(LinkImport(source)) }, modifier = link, interactionSource = linkInput,
                                    contentPadding = PaddingValues(0.dp)) {
                                    Text("По ссылке", color = Color.White)
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

@Composable
internal fun PlaylistControls(app: McrateApplication, title: String, key: String, songs: List<Song>,
    extra: @Composable () -> Unit = {}) {
    Column(Modifier.padding(horizontal = Metrics.gutter, vertical = Metrics.gap)) {
        val batch by app.offline.batch.collectAsState()
        val active = batch?.takeIf { it.key == key }
        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
            if (songs.isNotEmpty()) {
                PressIconButton(onClick = { if (active != null) app.offline.cancelBatch() else app.offline.saveAll(key, songs) },
                    enabled = batch == null || active?.stopping == false) {
                    if (active == null) Icon(Icons.Rounded.DownloadForOffline, "Скачать все")
                    else Box(contentAlignment = Alignment.Center) {
                        CircularProgressIndicator(progress = { active.done.toFloat() / active.total },
                            modifier = Modifier.size(30.dp), strokeWidth = 2.dp, trackColor = LocalContentColor.current.copy(alpha = .2f))
                        Icon(Icons.Rounded.Close, "Отменить скачивание", Modifier.size(18.dp))
                    }
                }
                SharePlaylist(app, title, songs, compact = true)
            }
            extra()
            Spacer(Modifier.weight(1f))
            if (songs.isNotEmpty()) {
                PressIconButton(onClick = { app.playList(songs.shuffled(), 0) }) { Icon(Icons.Rounded.Shuffle, "Перемешать") }
                MaterialPress(Modifier.size(54.dp)) { pressed, source ->
                    FilledIconButton(onClick = { app.playList(songs, 0) }, modifier = pressed, interactionSource = source) {
                        Icon(Icons.Rounded.PlayArrow, "Слушать", Modifier.size(32.dp))
                    }
                }
            }
        }
        if (batch != null) Text(when {
            active == null -> "Загружается другой список"
            active.stopping -> "Остановка…"
            else -> "Обработано: ${active.done} из ${active.total}"
        }, style = MaterialTheme.typography.labelLarge)
    }
}

@Composable
internal fun PlaylistHeart(music: Music, mix: Mix) {
    val favorite = mix.id in music.library.favoritePlaylists
    var show by remember { mutableStateOf(false) }
    PressIconButton(onClick = { show = true }) {
        Icon(if (favorite) Icons.Rounded.Favorite else Icons.Rounded.FavoriteBorder, "Плейлист в Любимых",
            tint = if (favorite) MaterialTheme.colorScheme.primary else LocalContentColor.current)
    }
    if (show) AlertDialog(onDismissRequest = { show = false }, title = { Text("В «Любимые»") }, text = {
        Column {
            PressTextButton(onClick = { show = false; music.app.likeTracks(mix.songs) }, enabled = mix.songs.isNotEmpty()) {
                Icon(Icons.Rounded.MusicNote, null)
                Text("Добавить все треки отдельно")
            }
            PressTextButton(onClick = { show = false; music.app.favoritePlaylist(mix) }) {
                Icon(Icons.Rounded.LibraryMusic, null)
                Text(when {
                    favorite -> "Убрать карточку плейлиста"
                    mix.id == null -> "Сохранить копию одной карточкой"
                    else -> "Добавить плейлист одной карточкой"
                })
            }
        }
    }, confirmButton = { PressTextButton(onClick = { show = false }) { Text("Отмена") } })
}

@Composable
internal fun PlaylistMenu(rename: () -> Unit, delete: () -> Unit) {
    var menu by remember { mutableStateOf(false) }
    Box {
        PressIconButton(onClick = { menu = true }) { Icon(Icons.Rounded.MoreVert, "Меню плейлиста") }
        DropdownMenu(expanded = menu, onDismissRequest = { menu = false }) {
            PressMenuItem("Переименовать") { menu = false; rename() }
            PressMenuItem("Удалить") { menu = false; delete() }
        }
    }
}
