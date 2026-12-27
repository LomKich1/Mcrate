package dev.mcrate.android

import androidx.media3.common.AudioAttributes
import androidx.media3.common.C
import androidx.media3.common.MediaItem
import androidx.media3.common.MediaMetadata
import androidx.media3.common.Player
import androidx.media3.exoplayer.ExoPlayer
import androidx.media3.session.MediaSession
import androidx.media3.session.MediaSessionService
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.flow.filterNotNull
import kotlinx.coroutines.launch
import uniffi.mcrate_ffi.LocalPlaylist

/** Сессия и аудиофокус принадлежат сервису, а не экрану плеера. */
class PlaybackService : MediaSessionService() {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
    private val app get() = application as McrateApplication
    private lateinit var player: ExoPlayer
    private lateinit var session: MediaSession

    override fun onCreate() {
        super.onCreate()
        player = ExoPlayer.Builder(this)
            .setAudioAttributes(AudioAttributes.DEFAULT, true)
            .setHandleAudioBecomingNoisy(true)
            .setWakeMode(C.WAKE_MODE_LOCAL)
            .build()
        session = MediaSession.Builder(this, player).build()
        player.addListener(object : Player.Listener {
            override fun onMediaItemTransition(mediaItem: MediaItem?, reason: Int) {
                if (mediaItem == null) return
                val index = player.currentMediaItemIndex
                scope.launch { app.select(index) }
            }
        })
        scope.launch {
            app.restore()
            app.playlists.filterNotNull().collect { updateTimeline(it) }
        }
    }

    /** В первой версии очередь только растёт: добавление файлов не прерывает играющий трек. */
    private fun updateTimeline(playlist: LocalPlaylist) {
        val count = player.mediaItemCount
        val added = playlist.tracks.drop(count).map { track ->
            MediaItem.Builder()
                .setUri(track.uri)
                .setMediaId(track.uri)
                .setMediaMetadata(MediaMetadata.Builder().setTitle(track.title).build())
                .build()
        }
        if (added.isEmpty()) return
        if (count == 0) {
            player.setMediaItems(added, playlist.position.toInt(), 0L)
        } else {
            player.addMediaItems(added)
        }
    }

    override fun onGetSession(controllerInfo: MediaSession.ControllerInfo) = session

    override fun onDestroy() {
        scope.cancel()
        session.release()
        player.release()
        super.onDestroy()
    }
}
