package dev.mcrate.android

import android.app.Application
import android.content.Intent
import android.net.Uri
import android.provider.OpenableColumns
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.withContext
import uniffi.mcrate_ffi.LocalPlaylist
import uniffi.mcrate_ffi.LocalQueue
import uniffi.mcrate_ffi.LocalTrack
import java.io.IOException

/** Одна очередь на процесс: поворот экрана не создаёт второй экземпляр Rust-хранилища. */
class McrateApplication : Application() {
    private val io = Dispatchers.IO.limitedParallelism(1)
    private val queue by lazy { LocalQueue.open(filesDir.absolutePath) }
    private val updates = MutableStateFlow<LocalPlaylist?>(null)
    internal val playlists = updates.asStateFlow()

    internal suspend fun restore() = withContext(io) {
        updates.value = queue.playlist()
    }

    internal suspend fun select(index: Int) = withContext(io) {
        queue.select(index.toUInt())
    }

    /** Не сохраняем временные URI: после перезапуска приложение потеряло бы к ним доступ. */
    internal suspend fun importDocuments(uris: List<Uri>): Int = withContext(io) {
        val tracks = uris.mapNotNull { document(it) }
        queue.append(tracks)
        updates.value = queue.playlist()
        uris.size - tracks.size
    }

    private fun document(uri: Uri): LocalTrack? {
        if (uri.scheme != "content") return null
        return try {
            val columns = arrayOf(OpenableColumns.DISPLAY_NAME)
            val name = contentResolver.query(uri, columns, null, null, null)?.use { cursor ->
                if (cursor.moveToFirst()) cursor.getString(0) else null
            }
            contentResolver.takePersistableUriPermission(uri, Intent.FLAG_GRANT_READ_URI_PERMISSION)
            LocalTrack(uri.toString(), name?.takeIf { it.isNotBlank() } ?: "Аудиофайл")
        } catch (_: SecurityException) {
            null
        } catch (_: IllegalArgumentException) {
            null
        } catch (_: IOException) {
            null
        }
    }
}
