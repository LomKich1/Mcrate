package dev.mcrate.android

import android.content.Intent
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts.OpenDocument
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Share
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.style.TextOverflow
import kotlinx.coroutines.*

@Composable
internal fun SharePlaylist(app: McrateApplication, title: String, songs: List<Song>, compact: Boolean = false) {
    if (songs.isEmpty()) return
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var busy by remember { mutableStateOf(false) }
    val share: () -> Unit = action@{
        if (busy) return@action
        busy = true
        scope.launch {
            try {
                val send = withContext(Dispatchers.IO) { app.playlistIntent(PlaylistFile(title, songs)) }
                context.startActivity(Intent.createChooser(send, "Поделиться плейлистом"))
            } catch (e: CancellationException) { throw e }
            catch (_: IllegalArgumentException) { app.report("Допустимо до 5000 треков и 8 МБ на плейлист") }
            catch (_: Exception) { app.report("Не удалось отправить плейлист") }
            finally { busy = false }
        }
    }
    if (compact) PressIconButton(onClick = share, enabled = !busy) {
        if (busy) LoadingMark() else Icon(Icons.Rounded.Share, "Поделиться")
    } else if (busy) LoadingRow() else PressTonalButton(modifier = Modifier.padding(horizontal = Metrics.gutter), onClick = share) {
        Icon(Icons.Rounded.Share, null)
        Spacer(Modifier.width(Metrics.inset))
        Text("Поделиться")
    }
}

@Composable
internal fun rememberPlaylistPicker(): () -> Unit {
    val activity = LocalContext.current as? MainActivity ?: return {}
    val picker = rememberLauncherForActivityResult(OpenDocument()) { it?.let(activity.receiver::open) }
    return { picker.launch(arrayOf("*/*")) }
}

@Composable
internal fun PlaylistPreview(app: McrateApplication, receiver: PlaylistReceiver) {
    val file = receiver.pending
    if (file == null && !receiver.loading) return
    val services by app.searchCoordinator.sources.collectAsState()
    var name by remember(file) { mutableStateOf(file?.name.orEmpty()) }
    var target by remember(file) { mutableStateOf<String?>(null) }
    val missing = remember(file) { file?.songs?.count { it.id.isBlank() } ?: 0 }
    AlertDialog(onDismissRequest = receiver::cancel, title = { Text("Новый плейлист") }, text = {
        Column(Modifier.verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(Metrics.inset)) {
            if (receiver.loading) {
                LoadingRow()
                if (file != null && receiver.progress > 0) Text("Трек ${receiver.progress} из ${file.songs.size}")
            } else if (file != null) {
                OutlinedTextField(name, { name = it.take(120) }, label = { Text("Название") }, singleLine = true)
                Text("Треков: ${file.songs.size}", style = MaterialTheme.typography.titleMedium)
                file.songs.take(3).forEach { song ->
                    Text(listOf(song.artist, song.title).filter { it.isNotBlank() }.joinToString(" — "),
                        maxLines = 1, overflow = TextOverflow.Ellipsis)
                }
                if (missing > 0) {
                    Text("Без ссылки: $missing. Сначала ищем на устройстве. Куда отправить названия и исполнителей остальных?")
                    MaterialPress { pressed, input ->
                        FilterChip(target == null, { target = null }, modifier = pressed, interactionSource = input,
                            label = { Text("Только на устройстве") })
                    }
                    services.forEach { source ->
                        MaterialPress { pressed, input ->
                            FilterChip(target == source, { target = source }, modifier = pressed, interactionSource = input,
                                label = { Text(sourceName(source)) })
                        }
                    }
                }
            }
        }
    }, confirmButton = {
        if (!receiver.loading) PressButton({ receiver.confirm(name, target) }, enabled = name.isNotBlank()) { Text("Создать") }
    }, dismissButton = {
        if (!receiver.saving) PressTextButton(receiver::cancel) { Text("Отмена") }
    })
}
