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
            FilledTonalButton(onClick = action, modifier = Modifier.weight(1f).heightIn(min = 52.dp),
                shape = RoundedCornerShape(15.dp), contentPadding = PaddingValues(6.dp)) {
                Icon(icon, null)
                Spacer(Modifier.width(6.dp))
                Text(label)
            }
        }
    }
}

internal enum class ImportSource(override val title: String, val hint: String, val color: Color, val service: String? = null) : Destination {
    Spotify("Spotify", "JSON · CSV", Color(0xff12683c)),
    Vk("VK Музыка", "Ссылка", Color(0xff145ab9), "vk"),
    Yandex("Яндекс Музыка", "Ссылка", Color(0xffa23b12), "yandex"),
    Deezer("Deezer", "Ссылка", Color(0xff7525be), "deezer"),
    File("CSV и другие файлы", "TSV · TXT · M3U · M3U8", Color(0xff40506c)),
    Mcrate("Mcrate", "Плейлист JSON", Color(0xff006963)),
}

@Composable
internal fun ImportSources(padding: PaddingValues, open: (Destination) -> Unit) {
    val pick = rememberPlaylistPicker()
    LazyVerticalGrid(GridCells.Fixed(2), Modifier.fillMaxSize().padding(horizontal = Metrics.gutter),
        contentPadding = padding, horizontalArrangement = Arrangement.spacedBy(Metrics.gap),
        verticalArrangement = Arrangement.spacedBy(Metrics.gap)) {
        item(span = { GridItemSpan(maxLineSpan) }) { SectionTitle("Выберите источник") }
        items(ImportSource.entries) { source ->
            Surface(onClick = { if (source == ImportSource.Mcrate) pick() else open(source) },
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
                IconButton(onClick = { if (active != null) app.offline.cancelBatch() else app.offline.saveAll(key, songs) },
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
                IconButton(onClick = { app.playList(songs.shuffled(), 0) }) { Icon(Icons.Rounded.Shuffle, "Перемешать") }
                FilledIconButton(onClick = { app.playList(songs, 0) }, modifier = Modifier.size(54.dp)) {
                    Icon(Icons.Rounded.PlayArrow, "Слушать", Modifier.size(32.dp))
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
internal fun PlaylistMenu(rename: () -> Unit, delete: () -> Unit) {
    var menu by remember { mutableStateOf(false) }
    Box {
        IconButton(onClick = { menu = true }) { Icon(Icons.Rounded.MoreVert, "Меню плейлиста") }
        DropdownMenu(expanded = menu, onDismissRequest = { menu = false }) {
            DropdownMenuItem(text = { Text("Переименовать") }, onClick = { menu = false; rename() })
            DropdownMenuItem(text = { Text("Удалить") }, onClick = { menu = false; delete() })
        }
    }
}
