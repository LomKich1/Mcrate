package dev.mcrate.android

import android.app.Application
import android.net.Uri
import kotlinx.coroutines.*
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.asStateFlow
import uniffi.mcrate_ffi.CatalogException
import uniffi.mcrate_ffi.MusicLibrary
import uniffi.mcrate_ffi.OnlineCatalog
import uniffi.mcrate_ffi.SongInfo

internal data class LibraryState(
    val tracks: List<Song> = emptyList(), val likes: List<Song> = emptyList(), val history: List<Song> = emptyList(),
)

internal data class QueueUpdate(val songs: List<Song>, val index: Int, val request: Long)

/** Единственный экземпляр ядра в процессе. Диск и сеть не занимают главный поток Compose. */
class McrateApplication : Application() {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
    private val io = Dispatchers.IO.limitedParallelism(1)
    private val store by lazy { MusicLibrary.open(filesDir.absolutePath) }
    private val catalog by lazy { OnlineCatalog.open(cacheDir.absolutePath) }
    private val searches = Dispatchers.IO.limitedParallelism(2)
    private val updates = MutableStateFlow<QueueUpdate?>(null)
    private val collection = MutableStateFlow(LibraryState())
    private val results = MutableStateFlow(SearchState())
    private val notice = MutableStateFlow<String?>(null)
    private var searching: Job? = null
    private var request = 0L
    internal val playlists = updates.asStateFlow()
    internal val library = collection.asStateFlow()
    internal val search = results.asStateFlow()
    internal val message = notice.asStateFlow()
    internal fun clearMessage() { notice.value = null }
    internal fun report(text: String) { notice.value = text }
    internal fun resolve(id: String) = catalog.resolve(id)

    internal fun searchTracks(query: String, source: String) {
        searching?.cancel()
        val state = SearchState(query = query.trim(), source = source)
        results.value = state.copy(loading = state.query.isNotEmpty())
        if (state.query.isEmpty()) return
        searching = scope.launch {
            try {
                val tracks = withContext(searches) {
                    catalog.search(source.providerKey(), state.query).map { it.song() }
                }
                results.value = state.copy(tracks = tracks)
            } catch (error: CatalogException) {
                ensureActive()
                results.value = state.copy(error = error.userMessage())
            }
        }
    }

    private fun refreshCollection() {
        val data = store.collection()
        collection.value = LibraryState(data.local.map { it.song() }, data.likes.map { it.song() }, data.history.map { it.song() })
    }

    private fun publish(playId: String? = null) {
        val state = store.playlist()
        val songs = state.tracks.map { it.song() }
        val index = if (playId == null) state.position.toInt() else songs.indexOfFirst { it.id == playId }
        if (index < 0) return
        if (playId != null) request++
        updates.value = QueueUpdate(songs, index, request)
    }

    internal suspend fun restore() = withContext(io) {
        refreshCollection()
        publish()
    }

    internal fun play(song: Song) {
        scope.launch(io) {
            store.append(listOf(song.info()))
            publish(song.id)
        }
    }

    internal fun toggleLike(song: Song) {
        scope.launch(io) {
            store.toggleLike(song.info())
            refreshCollection()
        }
    }

    internal fun select(index: Int) {
        scope.launch(io) { store.select(index.toUInt()) }
    }

    internal fun played(id: String) {
        scope.launch(io) {
            store.played(id)
            refreshCollection()
        }
    }

    internal suspend fun importDocuments(uris: List<Uri>): Int {
        val tracks = withContext(Dispatchers.IO) { uris.mapNotNull { readDocument(it) } }
        addDocuments(tracks)
        return uris.size - tracks.size
    }

    internal suspend fun addDocuments(tracks: List<SongInfo>) = withContext(io) {
        store.append(tracks)
        refreshCollection()
        publish()
    }
}
