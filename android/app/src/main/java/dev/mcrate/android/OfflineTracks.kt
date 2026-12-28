package dev.mcrate.android

import android.net.Uri
import kotlinx.coroutines.*
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.asStateFlow
import uniffi.mcrate_ffi.CatalogException
import uniffi.mcrate_ffi.OnlineCatalog
import uniffi.mcrate_ffi.OfflineDownload
import java.io.File
import java.io.IOException
import java.util.UUID

private const val DOWNLOAD_LIMIT = 4

// Работники берут следующую запись на главном потоке, не ожидая окончания всей четвёрки.
internal suspend fun <T> downloadPool(items: List<T>, running: () -> Boolean, take: suspend (T) -> Unit) = coroutineScope {
    val queue = items.iterator()
    repeat(minOf(items.size, DOWNLOAD_LIMIT)) {
        launch { while (running() && queue.hasNext()) take(queue.next()) }
    }
}

internal data class DownloadBatch(val key: String, val total: Int, val done: Int = 0, val stopping: Boolean = false)

/// Постоянные копии отделены от вытесняемого кэша Media3. Имя не зависит от заголовка и ссылки.
@androidx.annotation.OptIn(androidx.media3.common.util.UnstableApi::class)
internal class OfflineTracks(
    private val app: McrateApplication,
    private val scope: CoroutineScope,
    private val catalog: () -> OnlineCatalog,
    private val index: suspend (Song, Boolean) -> Unit,
) {
    private val folder = File(app.filesDir, "offline")
    private val jobs = MutableStateFlow<Set<String>>(emptySet())
    val busy = jobs.asStateFlow()
    private val io = Dispatchers.IO.limitedParallelism(DOWNLOAD_LIMIT)
    private fun target(id: String) = File(folder, UUID.nameUUIDFromBytes(id.toByteArray()).toString())
    private val present = java.util.concurrent.ConcurrentHashMap.newKeySet<String>()
    private val scanned = scope.async(io) { folder.listFiles()?.filter { it.isFile && it.length() > 0 && !it.name.endsWith(".part") }
        ?.forEach { present.add(it.name) } }

    suspend fun ready() { scanned.await() }
    fun existing(id: String): File? = target(id).takeIf { it.name in present }

    private val cache = PlaybackCache(app)
    private val current = MutableStateFlow<DownloadBatch?>(null)
    val batch = current.asStateFlow()
    private val transfers = mutableSetOf<OfflineDownload>()

    fun cancelBatch() {
        val state = current.value ?: return
        current.value = state.copy(stopping = true)
        transfers.forEach { it.cancel() }
    }

    fun saveAll(key: String, songs: List<Song>) {
        if (current.value != null) return
        val pending = songs.distinctBy { it.id }.filter { it.id !in busy.value && existing(it.id) == null }
        if (pending.isEmpty()) return app.report("Все треки уже сохранены или загружаются")
        current.value = DownloadBatch(key, pending.size)
        scope.launch {
            var saved = 0
            var failed = 0
            try {
                downloadPool(pending, { current.value?.stopping == false }) { song ->
                    if (song.id !in busy.value && existing(song.id) == null) {
                        val error = saveOne(song, grouped = true)
                        if (error == null) saved++ else if (current.value?.stopping == false) failed++
                    }
                    current.value = current.value?.let { it.copy(done = it.done + 1) }
                }
                val prefix = if (current.value?.stopping == true) "Остановлено. " else ""
                app.report("${prefix}Скачано: $saved · Ошибок: $failed")
            } finally { current.value = null }
        }
    }

    fun save(song: Song) {
        if (song.id in busy.value || existing(song.id) != null) return
        scope.launch { app.report(saveOne(song, grouped = false) ?: "Сохранено в «Скачанные»") }
    }

    private suspend fun saveOne(song: Song, grouped: Boolean): String? {
        jobs.value += song.id
        val job = OfflineDownload()
        if (grouped) transfers.add(job)
        return try {
            withContext(io) { write(song, job, grouped) }
            index(song, true)
            null
        } catch (e: CatalogException) { e.userMessage() }
        catch (_: IOException) { "Не удалось сохранить файл. Проверьте свободное место." }
        catch (_: SecurityException) { "Нет доступа к исходному файлу" }
        finally {
            if (grouped) transfers.remove(job)
            job.close()
            jobs.value -= song.id
        }
    }

    private fun write(song: Song, job: OfflineDownload, grouped: Boolean) {
        folder.mkdirs()
        val file = target(song.id)
        val temp = File(folder, "${file.name}.part")
        try {
            if (song.source == "local") {
                val uri = Uri.parse(song.id.substringAfter(':'))
                val stream = app.contentResolver.openInputStream(uri) ?: throw IOException()
                stream.use { input -> temp.outputStream().use { input.copyTo(it) } }
            } else if (!cache.copyComplete(song.id, temp)) {
                if (grouped && current.value?.stopping == true) throw IOException()
                catalog().downloadTrack(song.id, temp.absolutePath, job)
            }
            if (grouped && current.value?.stopping == true) throw IOException()
            if (temp.length() == 0L || !temp.renameTo(file)) throw IOException()
            present.add(file.name)
        } finally { temp.delete() }
    }

    fun remove(song: Song) {
        if (song.id in busy.value) return
        // Не удаляем файл, на который ещё ссылается подготовленная очередь Media3.
        if (app.playlists.value?.songs?.any { it.id == song.id } == true) {
            app.report("Сначала запустите другую очередь без этого трека")
            return
        }
        scope.launch {
            val file = target(song.id)
            if (withContext(io) { file.delete() || !file.exists() }) {
                present.remove(file.name)
                index(song, false)
            } else app.report("Не удалось удалить копию")
        }
    }
}
