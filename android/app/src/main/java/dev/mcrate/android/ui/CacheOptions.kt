package dev.mcrate.android

import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.CleaningServices
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.platform.LocalContext
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.withContext

@androidx.annotation.OptIn(androidx.media3.common.util.UnstableApi::class)
@Composable
internal fun CacheOptions() {
    val context = LocalContext.current.applicationContext
    val cache = remember(context) { PlaybackCache(context) }
    var confirm by remember { mutableStateOf(false) }
    var clear by remember { mutableStateOf(false) }
    var size by remember { mutableStateOf("Подсчёт…") }
    LaunchedEffect(clear) {
        while (true) {
            val bytes = withContext(Dispatchers.IO) { if (clear) cache.clear() else cache.size() }
            size = bytes?.let { "%.1f из %d МиБ".format(it / 1048576.0, PlaybackCache.MAX_BYTES / 1048576) } ?: "Кэш недоступен"
            if (clear) { clear = false; break }
            delay(3000)
        }
    }
    SettingsGroup("Кэш потока", Setting(Icons.Rounded.CleaningServices, "Очистить кэш", if (clear) "Очистка…" else size) {
        if (!clear) confirm = true
    })
    LyricsCacheOptions()
    if (confirm) AlertDialog(onDismissRequest = { confirm = false }, title = { Text("Очистить кэш?") },
        text = { Text("Скачанные треки, текущий и следующий трек останутся на устройстве.") },
        confirmButton = { TextButton(onClick = { confirm = false; clear = true }) { Text("Очистить") } },
        dismissButton = { TextButton(onClick = { confirm = false }) { Text("Отмена") } })
}

@Composable
internal fun LyricsCacheOptions() {
    val app = LocalContext.current.applicationContext as McrateApplication
    var confirm by remember { mutableStateOf(false) }
    var clearing by remember { mutableStateOf(false) }
    var count by remember { mutableIntStateOf(0) }
    LaunchedEffect(clearing) {
        if (clearing) {
            val ok = app.clearLyricsCache()
            app.report(if (ok) "Кэш текстов очищен" else "Не удалось удалить все расшифровки")
            clearing = false
        } else count = withContext(Dispatchers.IO) { Transcript.count(app) }
    }
    SettingsGroup("Тексты треков", Setting(Icons.Rounded.CleaningServices, "Очистить кэш текстов",
        if (clearing) "Очистка…" else "Сохранённых расшифровок: $count") { if (!clearing) confirm = true })
    if (confirm) AlertDialog(onDismissRequest = { confirm = false }, title = { Text("Очистить кэш текстов?") },
        text = { Text("Тексты и метки времени придётся получить заново. Музыка и модели ИИ останутся на устройстве.") },
        confirmButton = { TextButton(onClick = { confirm = false; clearing = true }) { Text("Очистить") } },
        dismissButton = { TextButton(onClick = { confirm = false }) { Text("Отмена") } })
}
