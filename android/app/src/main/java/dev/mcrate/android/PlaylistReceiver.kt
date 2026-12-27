package dev.mcrate.android

import android.app.Application
import android.net.Uri
import androidx.compose.runtime.*
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.viewModelScope
import kotlinx.coroutines.*
import uniffi.mcrate_ffi.TransferJob

internal class PlaylistReceiver(application: Application) : AndroidViewModel(application) {
    private val app = application as McrateApplication
    var pending by mutableStateOf<PlaylistFile?>(null)
        private set
    var loading by mutableStateOf(false)
        private set
    var saving by mutableStateOf(false)
        private set
    var progress by mutableStateOf(0)
        private set
    private var work: Job? = null
    private var transfer: TransferJob? = null

    fun open(uri: Uri) {
        if (saving) return
        cancel()
        loading = true
        work = viewModelScope.launch {
            try {
                pending = withContext(Dispatchers.IO) { PlaylistFile.decode(app.readTrackList(uri)) }
                loading = false
            } catch (e: CancellationException) { throw e }
            catch (_: Exception) {
                loading = false
                app.report("Не удалось открыть плейлист Mcrate. Проверьте файл JSON и доступ к нему.")
            }
        }
    }

    fun cancel() {
        if (saving) return
        transfer?.cancel()
        transfer = null
        work?.cancel()
        pending = null
        progress = 0
        loading = false
    }

    fun confirm(name: String, service: String?) {
        val file = pending ?: return
        if (loading || name.isBlank()) return
        loading = true
        work = viewModelScope.launch {
            try {
                val songs = if (file.songs.none { it.id.isEmpty() }) file.songs else {
                    val job = TransferJob.create()
                    transfer = job
                    try { resolve(file.songs, service, job) }
                    finally {
                        if (transfer === job) transfer = null
                        job.close()
                    }
                }
                ensureActive()
                saving = true
                val added = if (songs.isEmpty()) null else app.saveImport(null, name.trim(), songs.map { it.info() })
                app.report(when {
                    songs.isEmpty() -> "Совпадений не найдено. Плейлист не создан."
                    added == null -> "Не удалось сохранить плейлист"
                    else -> "Создан плейлист «${name.trim()}». Добавлено: $added из ${file.songs.size}"
                })
            } catch (e: CancellationException) { throw e }
            catch (_: Exception) { app.report("Не удалось импортировать плейлист") }
            finally {
                if (isActive) {
                    loading = false; saving = false; transfer = null; pending = null; progress = 0
                }
            }
        }
    }

    private suspend fun resolve(songs: List<Song>, service: String?, job: TransferJob): List<Song> {
        fun key(song: Song) = song.artist.trim().lowercase() to song.title.trim().lowercase()
        val local = withContext(Dispatchers.IO) { app.localPlaylistSongs().associateBy(::key) }
        val matches = mutableMapOf<Pair<String, String>, Song?>()
        return songs.mapIndexedNotNull { index, song ->
            currentCoroutineContext().ensureActive()
            progress = index + 1
            if (song.id.isNotEmpty()) song else local[key(song)] ?: service?.let {
                val label = key(song)
                if (label !in matches) {
                    matches[label] = withContext(Dispatchers.IO) { app.matchSharedSong(song, it, job) }
                }
                matches[label]
            }
        }
    }

    override fun onCleared() { transfer?.cancel() }
}
