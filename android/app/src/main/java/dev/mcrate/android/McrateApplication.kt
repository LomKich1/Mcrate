package dev.mcrate.android

import android.app.Application
import android.net.Uri
import android.content.Intent
import android.provider.DocumentsContract
import java.time.LocalDate
import kotlinx.coroutines.*
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.flowOn
import kotlinx.coroutines.flow.stateIn
import kotlinx.coroutines.flow.SharingStarted
import uniffi.mcrate_ffi.MusicLibrary
import uniffi.mcrate_ffi.OnlineCatalog
import uniffi.mcrate_ffi.SongInfo

internal data class Mix(val title: String, val songs: List<Song>, val id: ULong? = null)

internal data class LibraryState(
    val tracks: List<Song> = emptyList(), val likes: List<Song> = emptyList(), val history: List<Song> = emptyList(),
    val picks: List<Mix> = emptyList(), val mixes: List<Mix> = emptyList(), val playlists: List<Mix> = emptyList(), val albums: List<Mix> = emptyList(),
    val downloaded: List<Song> = emptyList(),
    val cloud: CloudCollection = CloudCollection(),
    val favoritePlaylists: Set<ULong> = emptySet(),
)

internal data class QueueUpdate(val songs: List<Song>, val index: Int, val request: Long)

/** Единственный экземпляр ядра в процессе. Диск и сеть не занимают главный поток Compose. */
class McrateApplication : Application() {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
    internal val speechModels by lazy { SpeechModels(this, scope) }
    private val io = Dispatchers.IO.limitedParallelism(1)
    private val store by lazy { MusicLibrary.open(filesDir.absolutePath) }
    internal val routes by lazy { ProxyRoutes(this, scope) }
    private val accounts by lazy { OnlineCatalog.open(cacheDir.absolutePath) }
    private val catalog get() = if (routes.state.value.mode == RouteMode.Off) accounts else routes.catalog()
    private val searches = Dispatchers.IO.limitedParallelism(2)
    private val updates = MutableStateFlow<QueueUpdate?>(null)
    private val collection = MutableStateFlow(LibraryState())
    internal val soundCloud by lazy { SoundCloudSession(scope, TokenStore(this), ::keepSoundCloudLikes) { accounts } }

    // Вызов уже идёт на IO сессии. Rust сериализует запись, а публикация идёт в очереди медиатеки.
    private fun keepSoundCloudLikes(songs: List<SongInfo>) {
        if (songs.isNotEmpty() && store.importCloudLikes("soundcloud", songs) > 0u) {
            scope.launch(io) { refreshCollection() }
        }
    }

    override fun onCreate() {
        super.onCreate()
        routes.install()
        soundCloud.restore()
    }

    internal suspend fun cloudFollowing() = withContext(Dispatchers.IO) { accounts.soundcloudFollowing() }
    internal suspend fun cloudPlaylist(id: String) = withContext(Dispatchers.IO) { accounts.soundcloudPlaylist(id).map { it.song() } }

    internal val searchCoordinator by lazy { SearchCoordinator(scope, { catalog }, searches, getSharedPreferences("search", MODE_PRIVATE), routes) }
    internal val offline by lazy { OfflineTracks(this, scope, { catalog }) { song, saved ->
        withContext(io) { store.setDownloaded(song.info(), saved); refreshCollection() }
    } }
    internal val downloadVisuals by lazy { DownloadVisuals(scope, offline.busy) }
    internal fun offlineFile(id: String) = offline.existing(id)
    private val notice = MutableStateFlow<String?>(null)
    private var request = 0L
    internal val playlists = updates.asStateFlow()
    internal val library by lazy {
        combine(collection, soundCloud.collection) { local, cloud -> local.withAccount(cloud) }
            .flowOn(Dispatchers.Default).stateIn(scope, SharingStarted.Eagerly, collection.value)
    }
    internal val search get() = searchCoordinator.state
    internal val message = notice.asStateFlow()
    internal fun clearMessage() { notice.value = null }
    internal fun report(text: String) { notice.value = text }
    internal fun resolve(id: String): uniffi.mcrate_ffi.AudioLocation {
        val cloud = id.startsWith("soundcloud:")
        val state = routes.state.value
        return try { catalog.resolve(id) } catch (e: uniffi.mcrate_ffi.CatalogException.Network) {
            if (!routes.rotate(cloud, if (cloud) state.sc else state.yt)) throw e
            catalog.resolve(id)
        }
    }
    internal suspend fun trackLink(id: String) = withContext(Dispatchers.IO) { catalog.trackLink(id) }
    internal suspend fun clearLyricsCache() = withContext(Dispatchers.IO) {
        accounts.clearLyricsCache()
        routes.clearLyricsCache()
        Transcript.clear(this@McrateApplication)
    }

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

    internal suspend fun matchTracks(input: ImportInput, job: uniffi.mcrate_ffi.TransferJob, token: String?) = withContext(Dispatchers.IO) {
        if (input.file != null) {
            val bytes = readTrackList(input.file)
            ensureActive()
            catalog.importFile(store, job, input.target.key, input.fileName, bytes)
        } else (if (token == null) catalog else accounts).importLink(store, job, input.target.key, input.link, token)
    }

    // Отдельный гостевой каталог даже при прямом подключении и активном аккаунте.
    internal suspend fun publicPlaylist(service: String, link: String) = withContext(Dispatchers.IO) {
        routes.catalog().publicPlaylist(service, link.trim())
    }

    internal fun localPlaylistSongs() = store.collection().local.map { it.song() }

    internal fun matchSharedSong(song: Song, target: String, job: uniffi.mcrate_ffi.TransferJob): Song? {
        fun quote(value: String) = "\"${value.replace("\"", "\"\"")}\""
        val csv = "title,artist,duration_ms\n${quote(song.title)},${quote(song.artist)},${song.duration}\n"
        val report = catalog.importFile(store, job, target.providerKey(), "track.csv", csv.toByteArray())
        return report.matches.singleOrNull()?.takeIf { it.confident }?.song?.song()
    }

    internal suspend fun saveImport(id: ULong?, name: String, songs: List<SongInfo>) = withContext(io) {
        val added = store.saveImport(id, name, songs)
        if (added != null) refreshCollection()
        added
    }

    internal fun createPlaylist(name: String, song: Song?) = modify { createPlaylist(name, song?.info()) }
    internal fun moveTrack(id: ULong, song: Song, to: Int) = modify { movePlaylistTrack(id, song.info(), to.toUInt()) }
    internal fun deletePlaylist(id: ULong) = modify { deletePlaylist(id) }
    internal fun renamePlaylist(id: ULong, name: String) = modify { renamePlaylist(id, name) }
    internal fun editPlaylist(id: ULong, song: Song, add: Boolean) = modify { changePlaylist(id, song.info(), add) }

    private fun modify(update: MusicLibrary.() -> Boolean) {
        scope.launch(io) {
            if (store.update()) refreshCollection() else report("Плейлист не изменён. Проверьте название и список треков.")
        }
    }

    internal suspend fun reloadLibrary() = withContext(io) { refreshCollection() }

    private fun refreshCollection() {
        val data = store.collection()
        collection.value = LibraryState(data.local.map { it.song() }, data.likes.map { it.song() }, data.history.map { it.song() },
            data.picks.map { mix -> Mix(mix.title, mix.tracks.map { it.song() }) },
            data.mixes.map { mix -> Mix(mix.title, mix.tracks.map { it.song() }) },
            data.playlists.map { p -> Mix(p.name, p.songs.map { it.song() }, p.id) },
            data.albums.map { mix -> Mix(mix.title, mix.tracks.map { it.song() }) },
            data.downloads.map { it.song() }.filter { offlineFile(it.id) != null },
            favoritePlaylists = store.favoritePlaylistIds().toSet())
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

    internal fun likeTracks(songs: List<Song>) {
        scope.launch(io) {
            val count = store.likeTracks(songs.map { it.info() })
            refreshCollection()
            report(if (count == 0u) "Треки уже в «Любимых»" else "Добавлено в «Любимые»: $count")
        }
    }

    internal fun favoritePlaylist(mix: Mix) {
        scope.launch(io) {
            if (mix.id != null) store.toggleFavoritePlaylist(mix.id)
            else if (store.favoritePlaylistCopy(mix.title, mix.songs.map { it.info() }) == null) {
                report("Не удалось сохранить плейлист")
                return@launch
            }
            refreshCollection()
            if (mix.id == null) report("Копия плейлиста в «Любимых»")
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

    private val scanning = MutableStateFlow(false)
    internal val importing = scanning.asStateFlow()

    private fun knownDocuments() = collection.value.tracks.mapTo(hashSetOf()) { documentKey(Uri.parse(it.id.removePrefix("local:"))) }

    internal suspend fun importDocuments(uris: List<Uri>): Int = withContext(Dispatchers.IO) {
        val known = knownDocuments()
        val fresh = uris.filter { known.add(documentKey(it)) }
        val tracks = fresh.mapNotNull { readDocument(it) }
        if (tracks.isNotEmpty()) addDocuments(tracks)
        fresh.size - tracks.size
    }

    /// Импорт переживает поворот экрана. Теги читаются вне очереди диска, очередь воспроизведения обновляется один раз.
    internal fun importFolder(tree: Uri) {
        if (!scanning.compareAndSet(false, true)) return
        scope.launch(Dispatchers.IO) {
            try {
                contentResolver.takePersistableUriPermission(tree, Intent.FLAG_GRANT_READ_URI_PERMISSION)
                val known = knownDocuments()
                val tracks = mutableListOf<SongInfo>()
                var skipped = 0
                val failed = scanAudio(DocumentsContract.getTreeDocumentId(tree), { folderChildren(tree, it) }) { entry ->
                    val uri = DocumentsContract.buildDocumentUriUsingTree(tree, entry.id)
                    if (known.add(documentKey(uri))) {
                        val track = readDocument(uri, entry.name)
                        if (track != null) tracks.add(track) else skipped++
                    }
                }
                val added = if (tracks.isEmpty()) 0 else addDocuments(tracks)
                val result = if (added == 0) "Новых аудиофайлов нет" else "Добавлено треков: $added"
                report(if (failed + skipped == 0) result else "$result · Недоступно: ${failed + skipped}")
            } catch (_: SecurityException) { report("Нет доступа к папке. Выберите её заново.") }
            catch (_: IllegalArgumentException) { report("Не удалось открыть выбранную папку") }
            finally { scanning.value = false }
        }
    }

    internal suspend fun addDocuments(tracks: List<SongInfo>) = withContext(io) {
        offline.ready()
        if (updates.value == null) refreshCollection()
        val fresh = newDocuments(collection.value.tracks, tracks)
        if (fresh.isNotEmpty()) {
            store.append(fresh)
            refreshCollection()
            publish()
        }
        fresh.size
    }
}
