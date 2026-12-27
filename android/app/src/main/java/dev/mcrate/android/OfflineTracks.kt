package dev.mcrate.android

import android.net.Uri
import kotlinx.coroutines.*
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.asStateFlow
import uniffi.mcrate_ffi.CatalogException
import uniffi.mcrate_ffi.OnlineCatalog
import java.io.File
import java.io.IOException
import java.util.UUID

/// Постоянные копии отделены от вытесняемого кэша Media3. Имя не зависит от заголовка и ссылки.
internal class OfflineTracks(
    private val app: McrateApplication,
    private val scope: CoroutineScope,
    private val catalog: () -> OnlineCatalog,
    private val index: suspend (Song, Boolean) -> Unit,
) {
    private val folder = File(app.filesDir, "offline")
    private val jobs = MutableStateFlow<Set<String>>(emptySet())
    val busy = jobs.asStateFlow()
    private val io = Dispatchers.IO.limitedParallelism(2)
    private fun target(id: String) = File(folder, UUID.nameUUIDFromBytes(id.toByteArray()).toString())
    private val present = java.util.concurrent.ConcurrentHashMap.newKeySet<String>()
    private val scanned = scope.async(io) { folder.listFiles()?.filter { it.isFile && it.length() > 0 && !it.name.endsWith(".part") }
        ?.forEach { present.add(it.name) } }

    suspend fun ready() { scanned.await() }
    fun existing(id: String): File? = target(id).takeIf { it.name in present }

    fun save(song: Song) {
        if (song.id in busy.value || existing(song.id) != null) return
        jobs.value += song.id
        scope.launch {
            try {
                withContext(io) { write(song) }
                index(song, true)
                app.report("Сохранено в «Скачанные»")
            } catch (e: CatalogException) {
                app.report(if (e is CatalogException.Unavailable) "Сервис не разрешил скачивание оригинала" else e.userMessage())
            } catch (_: IOException) { app.report("Не удалось сохранить файл. Проверьте свободное место.") }
            catch (_: SecurityException) { app.report("Нет доступа к исходному файлу") }
            finally { jobs.value -= song.id }
        }
    }

    private fun write(song: Song) {
        folder.mkdirs()
        val file = target(song.id)
        val temp = File(folder, "${file.name}.part")
        try {
            if (song.source == "local") {
                val uri = Uri.parse(song.id.substringAfter(':'))
                val stream = app.contentResolver.openInputStream(uri) ?: throw IOException()
                stream.use { input -> temp.outputStream().use { input.copyTo(it) } }
            } else catalog().downloadOriginal(song.id, temp.absolutePath)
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
