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

internal data class Mix(val title: String, val songs: List<Song>)

internal data class LibraryState(
    val tracks: List<Song> = emptyList(), val likes: List<Song> = emptyList(), val history: List<Song> = emptyList(),
    val mixes: List<Mix> = emptyList(),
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
    internal suspend fun lyrics(song: Song) = withContext(Dispatchers.IO) { catalog.songText(song.info()) }

    /// Жанровая полка не меняет ни запрос, ни результаты на вкладке поиска.
    internal suspend fun discover(genre: String) = withContext(searches) {
        catalog.search("soundcloud", genre).map { it.song() }
    }

    internal fun searchTracks(query: String, source: String, typing: Boolean = false) {
        searching?.cancel()
        val state = SearchState(query = query.trim(), source = source)
        results.value = state.copy(loading = state.query.isNotEmpty())
        if (state.query.isEmpty()) return
        searching = scope.launch {
            try {
                // При продолжении ввода отменяется задержка, а устаревший ответ не попадёт в выдачу.
                if (typing) delay(280)
                results.value = withContext(searches) {
                    val tracks = catalog.search(source.providerKey(), state.query)
                    state.copy(tracks = tracks.map { it.song() }, suggestions = uniffi.mcrate_ffi.suggestions(state.query, tracks))
                }
            } catch (error: CatalogException) {
                ensureActive()
                results.value = state.copy(error = error.userMessage())
            }
        }
    }

    private fun refreshCollection() {
        val data = store.collection()
        collection.value = LibraryState(data.local.map { it.song() }, data.likes.map { it.song() }, data.history.map { it.song() },
            data.mixes.map { mix -> Mix(mix.title, mix.tracks.map { it.song() }) })
    }

    private fun publish(play: Boolean = false) {
        val state = store.playlist()
        if (play) request++
        updates.value = QueueUpdate(state.tracks.map { it.song() }, state.position.toInt(), request)
    }

    internal suspend fun restore() = withContext(io) {
        refreshCollection()
        publish()
    }

    internal fun play(song: Song) = playList(listOf(song), 0)

    internal fun playList(songs: List<Song>, index: Int) {
        scope.launch(io) {
            if (store.playList(songs.map { it.info() }, index.toUInt())) publish(play = true)
        }
    }

    internal fun toggleLike(song: Song) {
        scope.launch(io) {
            store.toggleLike(song.info())
            refreshCollection()
        }
    }

    internal fun select(index: Int, generation: Long) {
        // Событие старой сессии не должно сдвигать только что выбранный список.
        scope.launch(io) { if (generation == request) store.select(index.toUInt()) }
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
