package dev.mcrate.android

import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.media3.common.Player
import kotlinx.coroutines.delay
import uniffi.mcrate_ffi.CatalogException
import uniffi.mcrate_ffi.LineInfo
import uniffi.mcrate_ffi.SongText

/// Поиск выполняется по явному открытию текста, без отправки пути к локальному файлу.
@Composable
internal fun LyricsPane(app: McrateApplication, song: Song, player: Player, modifier: Modifier) = key(song.id) {
    var attempt by remember { mutableIntStateOf(0) }
    var loading by remember { mutableStateOf(true) }
    var result by remember { mutableStateOf<SongText?>(null) }
    var error by remember { mutableStateOf<String?>(null) }
    LaunchedEffect(attempt) {
        loading = true
        error = null
        try {
            result = app.lyrics(song)
        } catch (_: CatalogException) {
            error = "Не удалось загрузить текст"
        } finally { loading = false }
    }
    Box(modifier, contentAlignment = Alignment.Center) {
        val data = result
        when {
            loading -> CircularProgressIndicator()
            data?.instrumental == true -> Text("Инструментальная композиция")
            data == null || data.lines.isEmpty() -> Column(horizontalAlignment = Alignment.CenterHorizontally) {
                Text(error ?: "Текст не найден")
                TextButton(onClick = { attempt++ }) { Text("Повторить") }
            }
            else -> LyricLines(data, player)
        }
    }
}

@Composable
private fun LyricLines(data: SongText, player: Player) {
    val list = rememberLazyListState()
    val synced = data.lines.first().timeMs >= 0
    val reduced = LocalReduceMotion.current
    var active by remember { mutableIntStateOf(-1) }
    LaunchedEffect(data, player) {
        if (!synced) return@LaunchedEffect
        while (true) {
            val position = player.currentPosition
            active = data.lines.indexOfLast { it.timeMs <= position }
            delay(if (player.isPlaying) 120 else 400)
        }
    }
    LaunchedEffect(active) {
        if (active > 0 && !list.isScrollInProgress) {
            if (reduced) list.scrollToItem(active - 1) else list.animateScrollToItem(active - 1)
        }
    }
    LazyColumn(Modifier.fillMaxSize(), state = list, verticalArrangement = Arrangement.spacedBy(8.dp)) {
        itemsIndexed(data.lines) { index, line ->
            val action = if (synced && player.isCommandAvailable(Player.COMMAND_SEEK_IN_CURRENT_MEDIA_ITEM)) {
                Modifier.pressAction("Перейти к строке") { player.seekTo(line.timeMs) }
            } else Modifier
            Text(line.text, Modifier.fillMaxWidth().then(action).padding(vertical = 5.dp),
                style = MaterialTheme.typography.titleLarge, fontWeight = FontWeight.Bold,
                color = if (index == active) MaterialTheme.colorScheme.primary else if (synced)
                    MaterialTheme.colorScheme.onSurfaceVariant else MaterialTheme.colorScheme.onSurface)
        }
        item { Text(data.source.uppercase(), style = MaterialTheme.typography.labelMedium) }
    }
}
