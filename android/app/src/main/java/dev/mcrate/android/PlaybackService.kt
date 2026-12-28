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
    private val options = SharedPreferences.OnSharedPreferenceChangeListener { prefs, key ->
        if (key == AUTO_PLAY) player.setPauseAtEndOfMediaItems(!prefs.getBoolean(AUTO_PLAY, true))
    }

    override fun onCreate() {
        super.onCreate()
        lastRequest = app.playlists.value?.request ?: 0L
        player = ExoPlayer.Builder(this, LevelRenderersFactory(this))
            .setAudioAttributes(AudioAttributes.DEFAULT, true)
            .setPauseAtEndOfMediaItems(!preferences().getBoolean(AUTO_PLAY, true))
            .setHandleAudioBecomingNoisy(true)
            .setWakeMode(C.WAKE_MODE_LOCAL)
            .build()
        preferences().registerOnSharedPreferenceChangeListener(options)
        session = MediaSession.Builder(this, player).build()
        player.addListener(object : Player.Listener {
            override fun onMediaItemTransition(mediaItem: MediaItem?, reason: Int) {
                recorded = false
                if (mediaItem != null) app.select(player.currentMediaItemIndex, lastRequest)
            }

            override fun onEvents(player: Player, events: Player.Events) {
                if (events.containsAny(Player.EVENT_TIMELINE_CHANGED, Player.EVENT_MEDIA_ITEM_TRANSITION,
                        Player.EVENT_REPEAT_MODE_CHANGED, Player.EVENT_SHUFFLE_MODE_ENABLED_CHANGED)) {
                    val next = player.nextMediaItemIndex.takeIf { it != C.INDEX_UNSET }?.let { player.getMediaItemAt(it).mediaId }
                    PlaybackCache.protect(listOfNotNull(player.currentMediaItem?.mediaId, next))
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
        })
        scope.launch {
            app.restore()
            app.playlists.filterNotNull().collect { updateTimeline(it) }
        }
    }

    /** Добавление документов не сбрасывает текущий трек. Явный выбор запускаем после обновления списка. */
    private fun updateTimeline(update: QueueUpdate) {
        if (update.index !in update.songs.indices) return
        val play = update.request != lastRequest
        val count = player.mediaItemCount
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
        session.release()
        player.release()
        PlaybackCache.protect(emptyList())
        AudioLevels.clear()
        super.onDestroy()
    }
}
