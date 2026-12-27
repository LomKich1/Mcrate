package dev.mcrate.android

import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts.OpenDocument
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import uniffi.mcrate_ffi.TransferMatch
import uniffi.mcrate_ffi.TransferProgress
import uniffi.mcrate_ffi.TransferReport
import uniffi.mcrate_ffi.importSource

private const val NAME_LIMIT = 120
private const val LINK_LIMIT = 4096

@Composable
internal fun ImportPage(music: Music, padding: PaddingValues, close: () -> Unit) {
    val scope = rememberCoroutineScope()
    val session = remember(music.app) { ImportSession(music.app, scope) }
    DisposableEffect(session) { onDispose { session.cancel() } }
    val report = session.report
    val progress = session.progress
    val inset = PaddingValues(horizontal = Metrics.gutter, vertical = Metrics.gap)
    Box(Modifier.fillMaxSize().imePadding().testTag("importPage")) {
        when {
            progress != null -> Column(Modifier.padding(padding).padding(inset)) { ImportProgress(progress, session::cancel) }
            report != null -> ImportReview(session, report, music.library.playlists, padding, close)
            else -> ImportForm(session, padding)
        }
    }
}

@Composable
private fun ImportForm(session: ImportSession, padding: PaddingValues) {
    val input = session.input
    val picker = rememberLauncherForActivityResult(OpenDocument()) { it?.let(session::chooseFile) }
    var request by remember { mutableStateOf<String?>(null) }
    request?.let { TokenDialog({ request = null }, it, session::start) }
    LazyColumn(Modifier.fillMaxSize().padding(horizontal = Metrics.gutter), contentPadding = padding,
        verticalArrangement = Arrangement.spacedBy(Metrics.gap)) {
        item { SectionTitle("Откуда перенести") }
        item {
            if (input.file == null) {
                OutlinedTextField(input.link, { session.input = input.copy(link = it.take(LINK_LIMIT)); session.error = null },
                    Modifier.fillMaxWidth().testTag("importLink"), label = { Text("Ссылка на трек или плейлист") }, singleLine = true)
                ImportHint("Полная ссылка https:// на трек Яндекс Музыки, VK или Deezer либо плейлист Яндекс Музыки или Deezer. Для Яндекса и VK нужен ваш токен с доступом к API.")
            } else {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Text(input.fileName, Modifier.weight(1f), maxLines = 2, overflow = TextOverflow.Ellipsis)
                    PlainAction("Убрать файл", { session.input = input.copy(file = null, fileName = ""); session.error = null }) {
                        Icon(Icons.Rounded.Close, null)
                    }
                }
            }
        }
        item {
            FilledTonalButton(onClick = { picker.launch(arrayOf("*/*")) }, modifier = Modifier.fillMaxWidth()) {
                Icon(Icons.Rounded.UploadFile, null)
                Spacer(Modifier.width(Metrics.inset))
                Text(if (input.file == null) "Выбрать файл со списком" else "Выбрать другой файл")
            }
            ImportHint("CSV, TSV, TXT, M3U, M3U8 или экспорт Spotify (YourLibrary.json, Playlist*.json). До 8 МБ и 5000 записей.")
        }
        item { TargetOptions(session) }
        item {
            session.error?.let { Text(it, color = MaterialTheme.colorScheme.error) }
            Button(onClick = {
                if (input.file != null) session.start(null) else when (importSource(input.link)) {
                    "deezer" -> session.start(null)
                    "vk" -> request = "VK"
                    "yandex" -> request = "Яндекс Музыка"
                    else -> session.error = "Нужна полная ссылка на поддерживаемый трек или плейлист. Для Spotify выберите файл."
                }
            }, enabled = input.link.isNotBlank() || input.file != null, modifier = Modifier.fillMaxWidth()) { Text("Найти совпадения") }
        }
    }
}

@Composable
private fun TargetOptions(session: ImportSession) {
    val target = session.input.target
    SectionTitle("Где искать совпадения")
    ImportTarget.entries.forEach { option ->
        Row(Modifier.fillMaxWidth().heightIn(min = Metrics.touch).pressAction { session.input = session.input.copy(target = option) },
            verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Metrics.gap)) {
            RadioButton(option == target, onClick = null)
            Text(option.label)
        }
    }
    ImportHint(if (target == ImportTarget.Local) "Поиск среди уже добавленных файлов на устройстве. Аудио не копируется."
        else "В ${target.label} отправятся запросы по исполнителю и названию. Аудио не скачивается. Перед сохранением вы проверите совпадения.")
}

@Composable
private fun ImportProgress(progress: TransferProgress, cancel: () -> Unit) {
    if (progress.total == 0u) {
        Text("Читаем список…")
        LinearProgressIndicator(Modifier.fillMaxWidth())
    } else {
        Text("Обработано: ${progress.done} из ${progress.total} · найдено: ${progress.found}")
        LinearProgressIndicator(progress = { progress.done.toFloat() / progress.total.toFloat() }, modifier = Modifier.fillMaxWidth())
    }
    OutlinedButton(onClick = cancel) { Text("Отменить поиск") }
}

@Composable
private fun ImportHint(text: String) {
    Text(text, Modifier.padding(vertical = Metrics.inset), style = MaterialTheme.typography.bodyMedium,
        color = MaterialTheme.colorScheme.onSurfaceVariant)
}

/// Здесь нельзя запускать очередь: это сравнение исходных записей с кандидатами, не обычный список треков.
@Composable
internal fun ImportReview(session: ImportSession, result: TransferReport, lists: List<Mix>, padding: PaddingValues, close: () -> Unit) {
    val matches = result.matches
    val chosen = remember(result) { mutableStateMapOf<Int, Unit>().apply {
        matches.forEachIndexed { i, row -> if (row.confident) put(i, Unit) }
    } }
    var id by remember { mutableStateOf<ULong?>(null) }
    var name by remember { mutableStateOf(session.input.fileName.substringBeforeLast('.').take(NAME_LIMIT).ifBlank { "Импорт" }) }
    LazyColumn(Modifier.fillMaxSize().padding(horizontal = Metrics.gutter), contentPadding = padding,
        verticalArrangement = Arrangement.spacedBy(Metrics.inset)) {
        item {
            SectionTitle("Найдено: ${matches.size}")
            ImportSummary(result)
            TextButton(onClick = { session.report = null; session.error = null }, enabled = !session.saving) { Text("Изменить поиск") }
        }
        if (matches.isNotEmpty()) {
            item { ImportDestination(lists, id, { id = it }, name) { name = it.take(NAME_LIMIT) } }
            item {
                session.error?.let { Text(it, color = MaterialTheme.colorScheme.error) }
                Button(onClick = { session.save(id, name, chosen.keys.toSet(), close) }, modifier = Modifier.fillMaxWidth(),
                    enabled = !session.saving && chosen.isNotEmpty() && (id != null || name.isNotBlank())) {
                    Text("Добавить в плейлист · ${chosen.size}")
                }
                if (matches.any { !it.confident }) ImportHint("Проверьте строки со знаком «?». Они не выбраны автоматически.")
                TextButton(onClick = {
                    if (chosen.size == matches.size) chosen.clear() else matches.indices.forEach { chosen[it] = Unit }
                }) { Text(if (chosen.size == matches.size) "Снять выделение" else "Выбрать все") }
            }
            itemsIndexed(matches, key = { _, row -> row.song.id }) { index, row ->
                MatchCard(row, index in chosen) { if (chosen.remove(index) == null) chosen[index] = Unit }
            }
        }
        if (result.missing.isNotEmpty()) {
            item { SectionTitle("Не найдены · ${result.missing.size}") }
            items(result.missing) { Text(it) }
        }
    }
}

@Composable
private fun ImportSummary(result: TransferReport) {
    result.message?.let { Text(it, color = MaterialTheme.colorScheme.error) }
    val details = listOf("Повторы" to result.duplicates, "Пропущено" to result.skipped, "Ошибки" to result.failed,
        "Не обработано" to result.remaining).filter { it.second > 0u }
    if (details.isNotEmpty()) ImportHint(details.joinToString(" · ") { "${it.first}: ${it.second}" })
    if (result.truncated) ImportHint("Список ограничен первыми 5000 записями")
}

@Composable
private fun ImportDestination(lists: List<Mix>, id: ULong?, change: (ULong?) -> Unit, name: String, rename: (String) -> Unit) {
    var menu by remember { mutableStateOf(false) }
    if (lists.isNotEmpty()) Box {
        FilledTonalButton(onClick = { menu = true }, modifier = Modifier.fillMaxWidth()) {
            Text(lists.firstOrNull { it.id == id }?.title ?: "Новый плейлист", maxLines = 1, overflow = TextOverflow.Ellipsis)
            Icon(Icons.Rounded.ArrowDropDown, null)
        }
        DropdownMenu(expanded = menu, onDismissRequest = { menu = false }) {
            DropdownMenuItem(text = { Text("Новый плейлист") }, onClick = { change(null); menu = false })
            lists.forEach { list -> DropdownMenuItem(text = { Text(list.title) }, onClick = { change(list.id); menu = false }) }
        }
    }
    if (id == null) OutlinedTextField(name, rename, Modifier.fillMaxWidth().testTag("importName"),
        label = { Text("Название плейлиста") }, singleLine = true)
}

@Composable
private fun MatchCard(row: TransferMatch, selected: Boolean, toggle: () -> Unit) {
    Card(onClick = toggle, modifier = Modifier.fillMaxWidth()) {
        Row(Modifier.padding(Metrics.gap), verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(Metrics.gap)) {
            Checkbox(selected, onCheckedChange = null)
            Column(Modifier.weight(1f)) {
                Text(if (row.confident) row.original else "? ${row.original}", style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.primary, maxLines = 2, overflow = TextOverflow.Ellipsis)
                SongLabel(row.song.title, row.song.artist, Modifier.fillMaxWidth())
            }
        }
    }
}
