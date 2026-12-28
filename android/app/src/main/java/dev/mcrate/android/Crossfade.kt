package dev.mcrate.android

import androidx.media3.common.*
import androidx.media3.exoplayer.ExoPlayer
import androidx.media3.exoplayer.source.ShuffleOrder
import kotlin.math.cos
import kotlin.math.sin

/** Обе деки работают на главном потоке. За время перехода отвечает позиция, а не настенные часы. */
@androidx.annotation.OptIn(androidx.media3.common.util.UnstableApi::class)
internal class Crossfade(private val prepare: (Int) -> ExoPlayer, private val promote: (ExoPlayer) -> Unit) : Player.Listener {
    private var incoming: ExoPlayer? = null
    private var outgoing: ExoPlayer? = null
    private var blocked = false
    private var start = 0L
    private var length = 0L
    private var level = 1f
    private var fading = false

    override fun onIsPlayingChanged(isPlaying: Boolean) {
        if (!isPlaying) incoming?.pause()
    }

    override fun onEvents(player: Player, events: Player.Events) {
        if (events.containsAny(Player.EVENT_POSITION_DISCONTINUITY, Player.EVENT_MEDIA_ITEM_TRANSITION,
                Player.EVENT_REPEAT_MODE_CHANGED, Player.EVENT_SHUFFLE_MODE_ENABLED_CHANGED,
                Player.EVENT_PLAYER_ERROR) || player.playbackState == Player.STATE_IDLE) reset()
    }

    fun reset() {
        blocked = false
        incoming?.release()
        incoming = null
        if (fading) outgoing?.volume = level
        outgoing = null
        fading = false
    }

    fun tick(player: ExoPlayer, seconds: Int): Long {
        if (blocked || seconds == 0 || !player.isPlaying) return if (fading) 30L else 400L
        val index = player.nextMediaItemIndex
        val duration = player.trackEnd()
        if (index == C.INDEX_UNSET || player.repeatMode == Player.REPEAT_MODE_ONE || duration <= 0L) return 300L
        val remaining = duration - player.currentPosition
        val window = minOf(seconds * 1000L, duration / 2)
        if (remaining > window + 2500L || window < 250L) return 200L
        val next = incoming ?: prepare(index).also {
            incoming = it
            outgoing = player
            copyModes(player, it)
            it.prepare()
        }
        if (next.playerError != null || next.currentMediaItemIndex != index || next.playbackState == Player.STATE_ENDED) {
            reset()
            blocked = true
            return 200L
        }
        if (next.playbackState != Player.STATE_READY) {
            if (fading) { reset(); blocked = true }
            return 30L
        }
        if (!fading) {
            val nextEnd = next.trackEnd()
            val limit = if (nextEnd > 0L) minOf(window, nextEnd / 2) else window
            if (remaining > limit || remaining < 200L) return 30L
            start = player.currentPosition
            length = (duration - start - 100L).coerceAtLeast(1L)
            level = player.volume
            fading = true
        }
        if (next.playbackParameters != player.playbackParameters) next.playbackParameters = player.playbackParameters
        if (!next.playWhenReady) next.play()
        blend(player, next)
        return 16L
    }

    // Каталог округляет до секунд. Точную границу берём у декодера, но не у неполного потока.
    private fun Player.trackEnd(): Long {
        val known = currentMediaItem?.mediaMetadata?.durationMs ?: return duration
        return if (duration < known - 1000L) known else duration
    }

    private fun blend(player: ExoPlayer, next: ExoPlayer) {
        val fraction = ((player.currentPosition - start).toDouble() / length).coerceIn(0.0, 1.0)
        val angle = fraction * Math.PI / 2
        player.volume = level * cos(angle).toFloat()
        next.volume = level * sin(angle).toFloat()
        if (fraction == 1.0) {
            incoming = null
            outgoing = null
            fading = false
            promote(next)
        }
    }

    private fun copyModes(player: Player, next: ExoPlayer) {
        next.repeatMode = player.repeatMode
        next.playbackParameters = player.playbackParameters
        if (!player.shuffleModeEnabled) return
        val timeline = player.currentTimeline
        var index = timeline.getFirstWindowIndex(true)
        val order = IntArray(timeline.windowCount) {
            val current = index
            index = timeline.getNextWindowIndex(current, Player.REPEAT_MODE_OFF, true)
            current
        }
        next.setShuffleOrder(ShuffleOrder.DefaultShuffleOrder(order, System.nanoTime()))
        next.shuffleModeEnabled = true
    }
}
