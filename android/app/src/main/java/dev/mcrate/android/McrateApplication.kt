package dev.mcrate.android

import android.app.Application
import android.net.Uri
import java.time.LocalDate
import kotlinx.coroutines.*
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.asStateFlow
import uniffi.mcrate_ffi.MusicLibrary
import uniffi.mcrate_ffi.OnlineCatalog
import uniffi.mcrate_ffi.SongInfo

internal data class Mix(val title: String, val songs: List<Song>, val id: ULong? = null)

internal data class LibraryState(
    val tracks: List<Song> = emptyList(), val likes: List<Song> = emptyList(), val history: List<Song> = emptyList(),
    val picks: List<Mix> = emptyList(), val mixes: List<Mix> = emptyList(), val playlists: List<Mix> = emptyList(), val albums: List<Mix> = emptyList(),
    val downloaded: List<Song> = emptyList(),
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
    internal val soundCloud by lazy { SoundCloudSession(scope, TokenStore(this)) { catalog } }

    override fun onCreate() {
        super.onCreate()
        soundCloud.restore()
    }

    internal suspend fun cloudLikes() = withContext(Dispatchers.IO) { catalog.soundcloudLikes().map { it.song() } }
    internal suspend fun cloudLists() = withContext(Dispatchers.IO) { catalog.soundcloudLists() }
    internal suspend fun cloudFollowing() = withContext(Dispatchers.IO) { catalog.soundcloudFollowing() }
    internal suspend fun cloudPlaylist(id: String) = withContext(Dispatchers.IO) { catalog.soundcloudPlaylist(id).map { it.song() } }

    internal val searchCoordinator by lazy { SearchCoordinator(scope, { catalog }, searches) }
    internal val offline by lazy { OfflineTracks(this, scope, { catalog }) { song, saved ->
        withContext(io) { store.setDownloaded(song.info(), saved); refreshCollection() }
    } }
    internal fun offlineFile(id: String) = offline.existing(id)
    private val notice = MutableStateFlow<String?>(null)
    private var request = 0L
    internal val playlists = updates.asStateFlow()
    internal val library = collection.asStateFlow()
    internal val search get() = searchCoordinator.state
    internal val message = notice.asStateFlow()
    internal fun clearMessage() { notice.value = null }
    internal fun report(text: String) { notice.value = text }
    internal fun resolve(id: String) = catalog.resolve(id)
    internal suspend fun lyrics(song: Song) = withContext(Dispatchers.IO) { catalog.songText(song.info()) }

    internal fun searchTracks(query: String, source: String) = searchCoordinator.searchTracks(query, source)
    internal suspend fun knownArtist(artist: ArtistPage) = withContext(Dispatchers.Default) {
        val context = listOfNotNull(artist.seed) + search.value.tracks
        store.knownArtist(artist.source.providerKey(), artist.title, artist.id, context.map { it.info() })
    }
    internal suspend fun artistTracks(id: String, popular: Boolean) = withContext(Dispatchers.IO) {
        catalog.artistTracks(id, popular).map { it.song() }
    }
    internal suspend fun artistReleases(id: String) = withContext(Dispatchers.IO) { catalog.artistReleases(id) }
    internal suspend fun releaseTracks(id: String) = withContext(Dispatchers.IO) { catalog.releaseTracks(id).map { it.song() } }

    internal fun createPlaylist(name: String, song: Song?) = modify { createPlaylist(name, song?.info()) }
    internal fun deletePlaylist(id: ULong) = modify { deletePlaylist(id) }
    internal fun renamePlaylist(id: ULong, name: String) = modify { renamePlaylist(id, name) }
    internal fun editPlaylist(id: ULong, song: Song, add: Boolean) = modify { changePlaylist(id, song.info(), add) }

    private fun modify(update: MusicLibrary.() -> Boolean) {
        scope.launch(io) {
            if (store.update()) refreshCollection() else report("Плейлист не изменён. Проверьте название и список треков.")
        }
    }

    private fun refreshCollection() {
        val data = store.collection()
        collection.value = LibraryState(data.local.map { it.song() }, data.likes.map { it.song() }, data.history.map { it.song() },
            data.picks.map { mix -> Mix(mix.title, mix.tracks.map { it.song() }) },
            data.mixes.map { mix -> Mix(mix.title, mix.tracks.map { it.song() }) },
            data.playlists.map { p -> Mix(p.name, p.songs.map { it.song() }, p.id) },
            data.albums.map { mix -> Mix(mix.title, mix.tracks.map { it.song() }) },
            data.downloads.map { it.song() }.filter { offlineFile(it.id) != null })
    }

    private fun publish(play: Boolean = false) {
        val state = store.playlist()
        if (play) request++
        updates.value = QueueUpdate(state.tracks.map { it.song() }, state.position.toInt(), request)
    }

    internal suspend fun restore() = withContext(io) {
        offline.ready()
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

    internal suspend fun dropTracks(weekly: Boolean, preview: Boolean = false) = withContext(io) {
        store.dropTracks(LocalDate.now().toEpochDay(), weekly, preview).map { it.song() }
    }

    /// Запросы рекомендаций не занимают очередь диска и не задерживают поиск.
    internal fun refreshFeed() {
        scope.launch(Dispatchers.IO) {
            val changed = try { catalog.refreshFeed(store) } catch (_: uniffi.mcrate_ffi.CatalogException) { false }
            if (changed) withContext(io) { refreshCollection() }
        }
    }

    internal fun played(id: String) {
        val today = LocalDate.now().toEpochDay()
        scope.launch(io) {
            store.played(id, today)
            refreshCollection()
        }
    }

    internal suspend fun importDocuments(uris: List<Uri>): Int {
        val tracks = withContext(Dispatchers.IO) { uris.mapNotNull { readDocument(it) } }
        addDocuments(tracks)
        return uris.size - tracks.size
    }

    internal suspend fun addDocuments(tracks: List<SongInfo>) = withContext(io) {
        offline.ready()
        store.append(tracks)
        refreshCollection()
        publish()
    }
}
