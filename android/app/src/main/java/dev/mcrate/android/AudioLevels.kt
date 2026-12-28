package dev.mcrate.android

import android.content.Context
import android.media.MediaFormat
import android.os.Handler
import android.os.SystemClock
import androidx.media3.common.C
import androidx.media3.common.Format
import androidx.media3.common.MimeTypes
import androidx.media3.common.Timeline
import androidx.media3.common.util.UnstableApi
import androidx.media3.exoplayer.DefaultRenderersFactory
import androidx.media3.exoplayer.Renderer
import androidx.media3.exoplayer.audio.AudioRendererEventListener
import androidx.media3.exoplayer.audio.AudioSink
import androidx.media3.exoplayer.audio.ForwardingAudioSink
import androidx.media3.exoplayer.audio.MediaCodecAudioRenderer
import androidx.media3.exoplayer.mediacodec.MediaCodecSelector
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import java.nio.ByteBuffer
import uniffi.mcrate_ffi.PcmNormalizer
import kotlin.math.abs

/** Секунда звука разбита на равные интервалы по числу столбцов. */
private const val LEVEL_COUNT = 40
/** Время одного столбца в микросекундах. */
private const val STEP_US = 1_000_000L / LEVEL_COUNT
/** Ограничиваем число перерисовок примерно до 30 в секунду. */
private const val UPDATE_MS = 33L

/** Снимки последней секунды звука: новые пики справа. Опубликованные массивы не меняем. */
internal object AudioLevels {
    private val silence = FloatArray(LEVEL_COUNT)
    private val samples = MutableStateFlow(silence)
    val levels: StateFlow<FloatArray> = samples.asStateFlow()

    internal val observed get() = samples.subscriptionCount.value > 0

    internal fun clear() { samples.value = silence }

    internal fun publish(snapshot: FloatArray) { samples.value = snapshot }
}

/** После декодирования в формате PCM уже нет признаков DRM. Проверяем исходный формат
 * синхронно при смене выходного буфера, а не по запаздывающему событию интерфейса. */
@androidx.annotation.OptIn(UnstableApi::class)
internal class LevelRenderersFactory(context: Context, private val normalize: () -> Boolean) : DefaultRenderersFactory(context) {
    override fun buildAudioRenderers(
        context: Context, extensionRendererMode: Int, mediaCodecSelector: MediaCodecSelector,
        enableDecoderFallback: Boolean, audioSink: AudioSink, eventHandler: Handler,
        eventListener: AudioRendererEventListener, out: ArrayList<Renderer>,
    ) {
        val sink = LevelSink(audioSink, normalize)
        out += object : MediaCodecAudioRenderer(
            context, getCodecAdapterFactory(), mediaCodecSelector, enableDecoderFallback,
            eventHandler, eventListener, sink,
        ) {
            override fun onOutputFormatChanged(format: Format, mediaFormat: MediaFormat?) {
                sink.unprotected = format.drmInitData == null && format.cryptoType == C.CRYPTO_TYPE_NONE
                super.onOutputFormatChanged(format, mediaFormat)
            }
        }
    }
}

/** Всё состояние, кроме StateFlow, принадлежит потоку воспроизведения Media3. */
@androidx.annotation.OptIn(UnstableApi::class)
private class LevelSink(delegate: AudioSink, private val normalize: () -> Boolean) : ForwardingAudioSink(delegate) {
    private var raw: Format? = null
    private var meter: PcmNormalizer? = null
    private var output = ByteBuffer.allocateDirect(0)
    private var adjusted = false
    var unprotected = false
    private var pcm: PcmPeaks? = null
    private var retry = false
    private var playing = false
    private var lastUpdateMs = 0L

    override fun configure(config: AudioSink.AudioSinkConfig) {
        super.configure(config)
        val format = config.format
        pcm = if (unprotected && config.allowsLevels() && format.sampleMimeType == MimeTypes.AUDIO_RAW &&
            format.channelCount > 0 && format.sampleRate > 0
        ) PcmPeaks(format.pcmEncoding, format.channelCount, format.sampleRate) else null
        clearMeter()
        raw = format.takeIf { pcm != null && it.pcmEncoding == C.ENCODING_PCM_16BIT }
        retry = false
        AudioLevels.clear()
    }

    private fun AudioSink.AudioSinkConfig.allowsLevels(): Boolean {
        val uid = mediaPeriodId?.periodUid ?: return false
        val index = timeline.getIndexOfPeriod(uid)
        if (index == C.INDEX_UNSET) return false
        val period = timeline.getPeriod(index, Timeline.Period())
        val item = timeline.getWindow(period.windowIndex, Timeline.Window()).mediaItem
        val source = item.localConfiguration ?: return false
        return source.drmConfiguration == null
    }

    override fun handleBuffer(buffer: ByteBuffer, presentationTimeUs: Long, encodedAccessUnitCount: Int): Boolean {
        // При повторной записи отдаём тот же буфер, не измеряя его второй раз.
        if (!retry) {
            if (pcm != null && AudioLevels.observed) pcm?.read(buffer, presentationTimeUs)
            adjusted = raw != null && unprotected && normalize() && buffer.hasRemaining()
            if (adjusted) adjust(buffer, checkNotNull(raw)) else if (meter != null) clearMeter()
        }
        val consumed = super.handleBuffer(if (adjusted) output else buffer, presentationTimeUs, encodedAccessUnitCount)
        if (adjusted) buffer.position(buffer.limit() - output.remaining())
        retry = !consumed
        return consumed
    }

    private fun adjust(buffer: ByteBuffer, format: Format) {
        val processor = meter ?: PcmNormalizer(format.channelCount.toUShort(), format.sampleRate.toUInt()).also { meter = it }
        val bytes = ByteArray(buffer.remaining())
        buffer.duplicate().get(bytes)
        if (output.capacity() < bytes.size) output = ByteBuffer.allocateDirect(bytes.size).order(java.nio.ByteOrder.LITTLE_ENDIAN)
        output.clear()
        output.put(processor.process(bytes))
        output.flip()
    }

    private fun clearMeter() {
        meter?.close()
        meter = null
    }

    // При бесшовном переходе формат может не измениться, но замер относится только к одному треку.
    override fun setOutputStreamOffsetUs(outputStreamOffsetUs: Long) {
        clearMeter()
        super.setOutputStreamOffsetUs(outputStreamOffsetUs)
    }

    override fun release() {
        clearMeter()
        super.release()
    }

    override fun reset() {
        clearMeter()
        raw = null
        super.reset()
    }

    override fun getCurrentPositionUs(sourceEnded: Boolean): Long {
        val positionUs = super.getCurrentPositionUs(sourceEnded)
        val peaks = pcm ?: return positionUs
        if (!playing || positionUs == AudioSink.CURRENT_POSITION_NOT_SET) return positionUs
        if (!AudioLevels.observed) {
            // При возвращении на экран не показываем последний кадр старой подписки.
            if (lastUpdateMs != 0L) {
                lastUpdateMs = 0L
                AudioLevels.clear()
            }
            return positionUs
        }
        val now = SystemClock.elapsedRealtime()
        if (now - lastUpdateMs >= UPDATE_MS) {
            lastUpdateMs = now
            AudioLevels.publish(peaks.snapshot(positionUs))
        }
        return positionUs
    }

    override fun play() {
        super.play()
        playing = true
    }

    override fun pause() {
        super.pause()
        playing = false
        AudioLevels.clear()
    }

    override fun flush() {
        super.flush()
        clearMeter()
        retry = false
        pcm?.clear()
        AudioLevels.clear()
    }
}

/** Декодер опережает динамик. Храним только пики с метками времени, чтобы выбирать
 * окно по позиции аудиовыхода, а не по времени поступления буфера. */
@androidx.annotation.OptIn(UnstableApi::class)
private class PcmPeaks(private val encoding: Int, private val channels: Int, private val sampleRate: Int) {
    // Степень двойки для кольцевого индекса; 6,4 с с запасом на буферизацию вывода.
    private val times = LongArray(256) { C.TIME_UNSET }
    private val peaks = FloatArray(times.size)
    private val bytes = when (encoding) {
        C.ENCODING_PCM_8BIT -> 1
        C.ENCODING_PCM_16BIT -> 2
        C.ENCODING_PCM_24BIT -> 3
        C.ENCODING_PCM_32BIT, C.ENCODING_PCM_FLOAT -> 4
        else -> 0
    }

    fun clear() = times.fill(C.TIME_UNSET)

    fun read(buffer: ByteBuffer, timeUs: Long) {
        if (bytes == 0 || timeUs == C.TIME_UNSET) return
        val frames = buffer.remaining() / bytes / channels
        var offset = buffer.position()
        for (frame in 0 until frames) {
            val time = (timeUs + frame * C.MICROS_PER_SECOND / sampleRate) / STEP_US
            val index = slot(time)
            if (times[index] != time) {
                times[index] = time
                peaks[index] = 0f
            }
            repeat(channels) {
                // Для целочисленного PCM достаточно старших 16 бит с учётом знака.
                val sample = when (encoding) {
                    C.ENCODING_PCM_8BIT -> ((buffer.get(offset).toInt() and 255) - 128) / 128f
                    C.ENCODING_PCM_FLOAT -> buffer.getFloat(offset)
                    else -> buffer.getShort(offset + bytes - 2) / 32768f
                }
                val amplitude = abs(sample)
                if (amplitude > peaks[index]) peaks[index] = amplitude.coerceAtMost(1f)
                offset += bytes
            }
        }
    }

    private fun slot(time: Long) = time.toInt() and times.lastIndex

    fun snapshot(positionUs: Long) = FloatArray(LEVEL_COUNT) { i ->
        // Незаконченный интервал может содержать пик, который ещё не прозвучал.
        val time = positionUs / STEP_US - LEVEL_COUNT + i
        val index = slot(time)
        if (times[index] == time) peaks[index] else 0f
    }
}
