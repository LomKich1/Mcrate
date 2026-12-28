package dev.mcrate.android

import android.net.Uri
import android.content.SharedPreferences
import androidx.media3.common.*
import androidx.media3.exoplayer.ExoPlayer
import androidx.media3.exoplayer.source.DefaultMediaSourceFactory
import androidx.media3.exoplayer.source.MediaSource
import androidx.media3.session.MediaSession
import androidx.media3.session.MediaSessionService
import kotlinx.coroutines.*
import kotlinx.coroutines.flow.filterNotNull

/** Сессия и аудиофокус принадлежат сервису, а не экрану плеера. */
@androidx.annotation.OptIn(androidx.media3.common.util.UnstableApi::class)
class PlaybackService : MediaSessionService() {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
    private val app get() = application as McrateApplication
    private val factory by lazy { DefaultMediaSourceFactory(this) }
    private val playbackCache by lazy { PlaybackCache(applicationContext) }
    private lateinit var player: ExoPlayer
    private lateinit var session: MediaSession
    private var lastRequest = 0L
    private var recorded = false
    @Volatile private var normalize = true
    private var seconds = 0
    private var ticker: Job? = null

    private fun updateTicker() {
        if (!player.isPlaying || seconds == 0) {
            ticker?.cancel()
            ticker = null
        } else if (ticker == null) {
            ticker = scope.launch {
                yield()
                while (isActive) delay(fade.tick(player, seconds))
            }
        }
    }
    private var songs = emptyList<Song>()
    private val fade = Crossfade({ index ->
        createPlayer(false).apply {
            volume = 0f
            setMediaSources(songs.map(::source), index, 0L)
        }
    }, ::promote)
    private val options = SharedPreferences.OnSharedPreferenceChangeListener { _, key ->
        if (key == AUTO_PLAY || key == CROSSFADE || key == NORMALIZE) configure()
    }

    private fun configure() {
        val prefs = preferences()
        normalize = prefs.getBoolean(NORMALIZE, true)
        val autoplay = prefs.getBoolean(AUTO_PLAY, true)
        val duration = if (autoplay) prefs.getInt(CROSSFADE, 3).coerceIn(0, 12) else 0
        if (duration != seconds) fade.reset()
        seconds = duration
        player.setPauseAtEndOfMediaItems(!autoplay)
        updateTicker()
    }

    private fun createPlayer(focus: Boolean) = ExoPlayer.Builder(this, LevelRenderersFactory(this) { normalize })
        .setAudioAttributes(AudioAttributes.DEFAULT, focus)
        .setHandleAudioBecomingNoisy(focus)
        .setWakeMode(C.WAKE_MODE_LOCAL)
        .build()

    private fun promote(next: ExoPlayer) {
        val previous = player
        previous.removeListener(listener)
        previous.removeListener(fade)
        player = next
        next.setHandleAudioBecomingNoisy(true)
        next.setAudioAttributes(AudioAttributes.DEFAULT, true)
        next.addListener(listener)
        next.addListener(fade)
        session.setPlayer(next)
        previous.release()
        app.select(next.currentMediaItemIndex, lastRequest)
        recorded = next.isPlaying
        if (recorded) next.currentMediaItem?.let { app.played(it.mediaId) }
        protect(next)
        updateTicker()
    }

    private fun protect(player: Player) {
        val next = player.nextMediaItemIndex.takeIf { it != C.INDEX_UNSET }?.let { player.getMediaItemAt(it).mediaId }
        PlaybackCache.protect(listOfNotNull(player.currentMediaItem?.mediaId, next))
    }

    override fun onCreate() {
        super.onCreate()
        lastRequest = app.playlists.value?.request ?: 0L
        player = createPlayer(true)
        configure()
        preferences().registerOnSharedPreferenceChangeListener(options)
        session = MediaSession.Builder(this, player).build()
        player.addListener(listener)
        player.addListener(fade)
        scope.launch {
            app.restore()
            app.playlists.filterNotNull().collect { updateTimeline(it) }
        }
    }

    private val listener = object : Player.Listener {
        override fun onIsPlayingChanged(isPlaying: Boolean) = updateTicker()

        override fun onMediaItemTransition(mediaItem: MediaItem?, reason: Int) {
            recorded = false
            if (mediaItem != null) app.select(player.currentMediaItemIndex, lastRequest)
        }

        override fun onEvents(player: Player, events: Player.Events) {
            if (events.containsAny(Player.EVENT_TIMELINE_CHANGED, Player.EVENT_MEDIA_ITEM_TRANSITION,
                    Player.EVENT_REPEAT_MODE_CHANGED, Player.EVENT_SHUFFLE_MODE_ENABLED_CHANGED)) {
                protect(player)
            }
            if (player.isPlaying && !recorded) {
                val id = player.currentMediaItem?.mediaId ?: return
                recorded = true
                app.played(id)
            }
        }

        override fun onPlayerError(error: PlaybackException) {
            val known = generateSequence<Throwable>(error) { it.cause }.filterIsInstance<StreamFailure>().firstOrNull()
            app.report(known?.reason ?: "Не удалось воспроизвести трек. Проверьте источник или выберите другой трек.")
        }
    }

    /** Добавление документов не сбрасывает текущий трек. Явный выбор запускаем после обновления списка. */
    private fun updateTimeline(update: QueueUpdate) {
        if (update.index !in update.songs.indices) return
        val play = update.request != lastRequest
        val count = player.mediaItemCount
        if (play || count < update.songs.size) {
            fade.reset()
            songs = update.songs
        }
        if (play || count == 0) {
            lastRequest = update.request
            recorded = false
            player.setMediaSources(update.songs.map(::source), update.index, 0L)
            if (play) {
                player.prepare()
                player.play()
            }
        } else if (count < update.songs.size) {
            player.addMediaSources(update.songs.drop(count).map(::source))
        }
    }

    private fun source(song: Song): MediaSource {
        val metadata = MediaMetadata.Builder().setTitle(song.title).setArtist(song.artist)
            .setDurationMs(song.duration.takeIf { it > 0 })
            .setArtworkUri(song.cover?.let(Uri::parse)).build()
        val saved = app.offlineFile(song.id)
        val uri = when {
            saved != null -> Uri.fromFile(saved)
            song.source == "local" -> Uri.parse(song.id.substringAfter(':'))
            else -> null
        }
        val item = MediaItem.Builder().setMediaId(song.id).setMediaMetadata(metadata)
            .setUri(uri ?: Uri.parse("mcrate://${song.source}/track")).build()
        return if (uri != null) factory.createMediaSource(item) else OnlineSource(item, playbackCache, app::resolve)
    }

    override fun onGetSession(controllerInfo: MediaSession.ControllerInfo) = session

    override fun onDestroy() {
        preferences().unregisterOnSharedPreferenceChangeListener(options)
        scope.cancel()
        fade.reset()
        session.release()
        player.release()
        PlaybackCache.protect(emptyList())
        AudioLevels.clear()
        super.onDestroy()
    }
}
