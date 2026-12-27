package dev.mcrate.android

import android.os.Handler
import android.os.Looper
import androidx.media3.common.MediaItem
import androidx.media3.common.MimeTypes
import androidx.media3.common.Timeline
import androidx.media3.datasource.TransferListener
import androidx.media3.exoplayer.source.CompositeMediaSource
import androidx.media3.exoplayer.source.ForwardingTimeline
import androidx.media3.exoplayer.source.MediaPeriod
import androidx.media3.exoplayer.source.MediaSource
import androidx.media3.exoplayer.upstream.Allocator
import kotlinx.coroutines.*
import kotlinx.coroutines.android.asCoroutineDispatcher
import uniffi.mcrate_ffi.AudioLocation
import uniffi.mcrate_ffi.CatalogException
import java.io.IOException

internal class StreamFailure(val reason: String) : IOException(reason)

/** Media3 готовит источник перед воспроизведением, а не во время поиска. Подписанная ссылка
 * остаётся внутри дочернего источника: в сессию и сохранённую очередь передаём только стабильный id. */
@androidx.annotation.OptIn(androidx.media3.common.util.UnstableApi::class)
internal class OnlineSource(
    private val item: MediaItem,
    private val factory: MediaSource.Factory,
    private val resolve: (String) -> AudioLocation,
) : CompositeMediaSource<Unit>() {
    private var request: Job? = null
    private var child: MediaSource? = null
    private var failure: IOException? = null

    override fun getMediaItem() = item

    override fun prepareSourceInternal(listener: TransferListener?) {
        super.prepareSourceInternal(listener)
        val playback = Handler(checkNotNull(Looper.myLooper())).asCoroutineDispatcher()
        request = CoroutineScope(playback).launch {
            try {
                val stream = withContext(Dispatchers.IO) { resolve(item.mediaId) }
                val resolved = item.buildUpon().setUri(stream.url)
                    .setMimeType(if (stream.hls) MimeTypes.APPLICATION_M3U8 else null).build()
                val source = factory.createMediaSource(resolved)
                child = source
                prepareChildSource(Unit, source)
            } catch (error: CatalogException) {
                failure = StreamFailure(error.userMessage())
            }
        }
    }

    override fun maybeThrowSourceInfoRefreshError() {
        failure?.let { throw it }
        super.maybeThrowSourceInfoRefreshError()
    }

    override fun onChildSourceInfoRefreshed(id: Unit, mediaSource: MediaSource, timeline: Timeline) {
        refreshSourceInfo(object : ForwardingTimeline(timeline) {
            override fun getWindow(index: Int, window: Timeline.Window, projection: Long): Timeline.Window =
                super.getWindow(index, window, projection).apply { mediaItem = item }
        })
    }

    override fun createPeriod(id: MediaSource.MediaPeriodId, allocator: Allocator, startPositionUs: Long): MediaPeriod =
        checkNotNull(child).createPeriod(id, allocator, startPositionUs)

    override fun releasePeriod(mediaPeriod: MediaPeriod) = checkNotNull(child).releasePeriod(mediaPeriod)

    override fun releaseSourceInternal() {
        request?.cancel()
        request = null
        super.releaseSourceInternal()
        child = null
        failure = null
    }
}
