package dev.mcrate.android

import android.content.Context
import android.net.Uri
import android.provider.OpenableColumns
import androidx.compose.runtime.*
import java.io.ByteArrayOutputStream
import java.io.IOException
import kotlinx.coroutines.*
import uniffi.mcrate_ffi.TransferJob
import uniffi.mcrate_ffi.TransferProgress
import uniffi.mcrate_ffi.TransferReport

internal const val MAX_LIST_BYTES = 8 * 1024 * 1024
private const val PROGRESS_INTERVAL = 150L

internal enum class ImportTarget(val key: String, val label: String) {
    Youtube("youtube-music", "YouTube Music"), SoundCloud("soundcloud", "SoundCloud"), Local("local", "Локальные файлы"),
}

internal data class ImportInput(
    val target: ImportTarget = ImportTarget.Youtube, val file: Uri? = null, val fileName: String = "", val link: String = "",
)

/// Только одноразовое чтение. Имена и размер из SAF не считаем доверенными, путь к файлу не нужен.
internal suspend fun Context.readTrackList(uri: Uri): ByteArray {
    require(uri.scheme == "content")
    return contentResolver.openInputStream(uri)?.use { input ->
        val buffer = ByteArray(DEFAULT_BUFFER_SIZE)
        val data = ByteArrayOutputStream()
        while (true) {
            currentCoroutineContext().ensureActive()
            val count = input.read(buffer)
            if (count < 0) break
            if (data.size() + count > MAX_LIST_BYTES) throw LargeList()
            data.write(buffer, 0, count)
        }
        data.toByteArray()
    } ?: throw IOException()
}

private class LargeList : IOException()

/// Состояние живёт только на экране импорта. Токен не попадает ни в модель, ни в сохранённое состояние.
internal class ImportSession(private val app: McrateApplication, private val scope: CoroutineScope) {
    var input by mutableStateOf(ImportInput())
    var progress by mutableStateOf<TransferProgress?>(null)
    var report by mutableStateOf<TransferReport?>(null)
    var error by mutableStateOf<String?>(null)
    var saving by mutableStateOf(false)
    var publicName by mutableStateOf<String?>(null)
        private set
    private var running: TransferJob? = null
    private var work: Job? = null

    fun chooseFile(uri: Uri) {
        if (uri.scheme != "content") { error = "Выберите файл через системный диалог"; return }
        error = null
        input = input.copy(file = uri, link = "", fileName = "Список треков")
        scope.launch {
            val name = withContext(Dispatchers.IO) {
                runCatching {
                    app.contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use {
                        if (it.moveToFirst()) it.getString(0) else null
                    }
                }.getOrNull()
            }
            if (input.file == uri && !name.isNullOrBlank()) input = input.copy(fileName = name)
        }
    }

    // Публичная ссылка уже содержит идентификаторы сервиса. Не ищем треки заново по названию.
    fun loadPublic(service: String) {
        if (progress != null) return
        val link = input.link
        error = null
        progress = TransferProgress(0u, 0u, 0u)
        work = scope.launch {
            try {
                val list = app.publicPlaylist(service, link)
                if (list.songs.isEmpty()) { error = "Нет доступных треков"; return@launch }
                publicName = list.name
                report = withContext(Dispatchers.Default) {
                    val rows = list.songs.distinctBy { it.id }.map {
                        uniffi.mcrate_ffi.TransferMatch(it.title, it, true)
                    }
                    TransferReport(rows, emptyList(), 0u, 0u, (list.songs.size - rows.size).toUInt(), 0u, false, null)
                }
            } catch (e: CancellationException) { throw e }
            catch (_: uniffi.mcrate_ffi.CatalogException.Network) { error = "Не удалось подключиться к сервису" }
            catch (_: Exception) { error = "Проверьте полную ссылку и доступность плейлиста без входа" }
            finally { if (isActive) progress = null }
        }
    }

    fun start(token: String?) {
        if (running != null) return
        val source = input
        val job = TransferJob.create()
        running = job
        error = null
        progress = job.progress()
        work = scope.launch(start = CoroutineStart.UNDISPATCHED) {
            val poll = launch {
                while (isActive) { delay(PROGRESS_INTERVAL); progress = job.progress() }
            }
            try {
                val result = app.matchTracks(source, job, token)
                if (result.matches.isEmpty() && result.message != null) error = result.message else report = result
            } catch (e: CancellationException) { throw e }
            catch (_: LargeList) { error = "Файл больше 8 МБ. Разделите список на части" }
            catch (_: Exception) { error = "Не удалось прочитать список. Проверьте доступ и повторите попытку" }
            finally {
                poll.cancel()
                if (running === job) { running = null; progress = null }
                job.close()
            }
        }
    }

    fun cancel() {
        running?.cancel()
        work?.cancel()
        running = null
        progress = null
    }

    fun save(id: ULong?, name: String, selection: Set<Int>, close: () -> Unit) {
        val result = report ?: return
        if (saving || selection.isEmpty()) return
        saving = true
        scope.launch {
            try {
                val songs = result.matches.mapIndexedNotNull { i, item -> item.song.takeIf { i in selection } }
                val added = app.saveImport(id, name.trim(), songs)
                if (added == null) { error = "Проверьте название и выбранный плейлист"; return@launch }
                app.report(if (added == 0u) "Все выбранные треки уже в плейлисте" else "Добавлено треков: $added")
                close()
            } finally { saving = false }
        }
    }
}
