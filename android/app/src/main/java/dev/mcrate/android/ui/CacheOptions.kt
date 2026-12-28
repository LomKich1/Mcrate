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
    if (confirm) AlertDialog(onDismissRequest = { confirm = false }, title = { Text("Очистить кэш?") },
        text = { Text("Скачанные треки, текущий и следующий трек останутся на устройстве.") },
        confirmButton = { TextButton(onClick = { confirm = false; clear = true }) { Text("Очистить") } },
        dismissButton = { TextButton(onClick = { confirm = false }) { Text("Отмена") } })
}
