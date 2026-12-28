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
internal fun ImportPage(music: Music, padding: PaddingValues, source: ImportSource, linkMode: Boolean, close: () -> Unit) {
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
            else -> ImportForm(session, source, linkMode, padding, music.app.routes.vpnActive.collectAsState().value)
        }
    }
}

@Composable
private fun ImportForm(session: ImportSession, source: ImportSource, linkMode: Boolean, padding: PaddingValues, vpnActive: Boolean) {
    val input = session.input
    val direct = linkMode && (source == ImportSource.SoundCloud || source == ImportSource.Youtube)
    val context = androidx.compose.ui.platform.LocalContext.current
    val picker = rememberLauncherForActivityResult(OpenDocument()) { it?.let(session::chooseFile) }
    var request by remember { mutableStateOf<String?>(null) }
    request?.let { TokenDialog({ request = null }, it, session::start) }
    LazyColumn(Modifier.fillMaxSize().padding(horizontal = Metrics.gutter), contentPadding = padding,
        verticalArrangement = Arrangement.spacedBy(Metrics.gap)) {
        item { SectionTitle(when {
            direct -> "Открытый плейлист без входа"
            linkMode -> "Ссылка · ${source.title}"
            source == ImportSource.Spotify -> "Выгрузка Spotify · JSON или CSV"
            source == ImportSource.File -> "CSV · TSV · TXT · M3U · M3U8"
            else -> "Выгрузка ${source.title} · CSV"
        }) }
        if (!linkMode) source.exportUrl()?.let { url -> item {
            PressTextButton(onClick = { context.launchExport(url) }) { Text("Открыть ${source.hint.substringBefore(" · ")}") }
        } }
        if (linkMode || input.file != null) item {
            if (linkMode) {
                OutlinedTextField(input.link, { session.input = input.copy(link = it.take(LINK_LIMIT)); session.error = null },
                    Modifier.fillMaxWidth().testTag("importLink"), label = { Text(if (direct) "Полная ссылка на плейлист" else "Ссылка на трек или плейлист") }, singleLine = true)
            } else {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Text(input.fileName, Modifier.weight(1f), maxLines = 2, overflow = TextOverflow.Ellipsis)
                    PlainAction("Убрать файл", { session.input = input.copy(file = null, fileName = ""); session.error = null }) {
                        Icon(Icons.Rounded.Close, null)
                    }
                }
            }
        }
        if (!linkMode) item {
            PressTonalButton(onClick = { picker.launch(arrayOf("*/*")) }, modifier = Modifier.fillMaxWidth()) {
                Icon(Icons.Rounded.UploadFile, null)
                Spacer(Modifier.width(Metrics.inset))
                Text(if (input.file == null) "Выбрать файл со списком" else "Выбрать другой файл")
            }
        }
        if (!direct) item { TargetOptions(session) }
        if (vpnActive && input.target != ImportTarget.Local) {
            item { ImportHint("С VPN сервис может найти не все треки. Если совпадений мало, смените сервер VPN и повторите поиск.") }
        }
        item {
            session.error?.let { Text(it, color = MaterialTheme.colorScheme.error) }
            PressButton(onClick = {
                if (direct) session.loadPublic(checkNotNull(source.service))
                else if (input.file != null) session.start(null)
                else if (importSource(input.link) != source.service) session.error = "Нужна полная ссылка на трек или плейлист ${source.title}."
                else when (source.service) {
                    "deezer" -> session.start(null)
                    "vk" -> request = "VK"
                    "yandex" -> request = "Яндекс Музыка"
                    else -> session.error = "Выберите файл со списком"
                }
            }, enabled = input.link.isNotBlank() || input.file != null, modifier = Modifier.fillMaxWidth()) { Text(if (direct) "Открыть плейлист" else "Найти совпадения") }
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
    if (target != ImportTarget.Local) ImportHint("В ${target.label} отправятся имена исполнителей и названия треков.")
}

@Composable
private fun ImportProgress(progress: TransferProgress, cancel: () -> Unit) {
    LoadingRow()
    if (progress.total != 0u) Text("Обработано: ${progress.done} из ${progress.total} · найдено: ${progress.found}")
    MaterialPress { pressed, source ->
        OutlinedButton(onClick = cancel, modifier = pressed, interactionSource = source) { Text("Отменить поиск") }
    }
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
    var name by remember { mutableStateOf((session.publicName ?: session.input.fileName.substringBeforeLast('.')).take(NAME_LIMIT).ifBlank { "Импорт" }) }
    LazyColumn(Modifier.fillMaxSize().padding(horizontal = Metrics.gutter), contentPadding = padding,
        verticalArrangement = Arrangement.spacedBy(Metrics.inset)) {
        item {
            SectionTitle("Найдено: ${matches.size}")
            ImportSummary(result)
            PressTextButton(onClick = { session.report = null; session.error = null }, enabled = !session.saving) { Text("Изменить поиск") }
        }
        if (matches.isNotEmpty()) {
            item { ImportDestination(lists, id, { id = it }, name) { name = it.take(NAME_LIMIT) } }
            item {
                session.error?.let { Text(it, color = MaterialTheme.colorScheme.error) }
                PressButton(onClick = { session.save(id, name, chosen.keys.toSet(), close) }, modifier = Modifier.fillMaxWidth(),
                    enabled = !session.saving && chosen.isNotEmpty() && (id != null || name.isNotBlank())) {
                    Text("Добавить в плейлист · ${chosen.size}")
                }
                if (session.saving) LoadingRow()
                PressTextButton(onClick = {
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
        PressTonalButton(onClick = { menu = true }, modifier = Modifier.fillMaxWidth()) {
            Text(lists.firstOrNull { it.id == id }?.title ?: "Новый плейлист", maxLines = 1, overflow = TextOverflow.Ellipsis)
            Icon(Icons.Rounded.ArrowDropDown, null)
        }
        DropdownMenu(expanded = menu, onDismissRequest = { menu = false }) {
            PressMenuItem("Новый плейлист") { change(null); menu = false }
            lists.forEach { list -> PressMenuItem(list.title) { change(list.id); menu = false } }
        }
    }
    if (id == null) OutlinedTextField(name, rename, Modifier.fillMaxWidth().testTag("importName"),
        label = { Text("Название плейлиста") }, singleLine = true)
}

@Composable
private fun MatchCard(row: TransferMatch, selected: Boolean, toggle: () -> Unit) {
    MaterialPress(Modifier.fillMaxWidth()) { pressed, source ->
        Card(onClick = toggle, modifier = pressed, interactionSource = source) {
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
}
