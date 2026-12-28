package dev.mcrate.android

import android.media.AudioFormat
import android.media.MediaCodec
import android.media.MediaExtractor
import android.media.MediaFormat
import android.net.Uri
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import java.io.File
import java.nio.ByteBuffer
import java.nio.ByteOrder

internal const val VoiceRate = 16000
private const val Window = VoiceRate * 24

/** Декодируем по одному фрагменту, не сохраняя весь PCM в памяти. */
@androidx.annotation.OptIn(androidx.media3.common.util.UnstableApi::class)
internal suspend fun McrateApplication.voiceAudio(song: Song, take: suspend (FloatArray) -> Unit) {
    val extractor = MediaExtractor()
    var temp: File? = null
    try {
        val saved = offlineFile(song.id)
        when {
            saved != null -> extractor.setDataSource(saved.path)
            song.source == "local" -> extractor.setDataSource(this, Uri.parse(song.id.substringAfter(':')), null)
            else -> {
                temp = File.createTempFile("lyrics-", ".audio", cacheDir)
                if (!PlaybackCache(this).copyComplete(song.id, temp)) throw IncompleteAudio()
                extractor.setDataSource(temp.path)
            }
        }
        val track = (0 until extractor.trackCount).first { extractor.getTrackFormat(it).getString(MediaFormat.KEY_MIME)?.startsWith("audio/") == true }
        val format = extractor.getTrackFormat(track)
        extractor.selectTrack(track)
        val decoder = MediaCodec.createDecoderByType(checkNotNull(format.getString(MediaFormat.KEY_MIME)))
        try {
            decoder.configure(format, null, null, 0)
            decoder.start()
            decoder.readVoice(extractor, take)
        } finally { decoder.release() }
    } finally {
        extractor.release()
        temp?.delete()
    }
}

internal class IncompleteAudio : Exception()

private suspend fun MediaCodec.readVoice(input: MediaExtractor, take: suspend (FloatArray) -> Unit) {
    var finished = false
    val info = MediaCodec.BufferInfo()
    val mix = MonoBuffer()
    while (true) {
        currentCoroutineContext().ensureActive()
        val slot = if (finished) -1 else dequeueInputBuffer(10000)
        if (slot >= 0) {
            val n = input.readSampleData(checkNotNull(getInputBuffer(slot)), 0)
            finished = n < 0
            if (finished) queueInputBuffer(slot, 0, 0, 0, MediaCodec.BUFFER_FLAG_END_OF_STREAM)
            else {
                check(input.sampleFlags and MediaExtractor.SAMPLE_FLAG_ENCRYPTED == 0)
                queueInputBuffer(slot, 0, n, input.sampleTime, 0)
                input.advance()
            }
        }
        val out = dequeueOutputBuffer(info, 10000)
        if (out < 0) continue
        val chunk = try {
            if (info.size > 0) mix.append(checkNotNull(getOutputBuffer(out)), getOutputFormat(out)) else null
        } finally { releaseOutputBuffer(out, false) }
        if (chunk != null) take(chunk)
        if (info.flags and MediaCodec.BUFFER_FLAG_END_OF_STREAM != 0) break
    }
    mix.tail()?.let { take(it) }
}

private class MonoBuffer {
    private var buffer = FloatArray(Window)
    private var count = 0
    private var phase = 0
    private var sum = 0f
    private var frames = 0
    fun tail() = if (count > 0) buffer.copyOf(count) else null

    fun append(bytes: ByteBuffer, format: MediaFormat): FloatArray? {
        val channels = format.getInteger(MediaFormat.KEY_CHANNEL_COUNT)
        val rate = format.getInteger(MediaFormat.KEY_SAMPLE_RATE)
        val encoding = if (format.containsKey(MediaFormat.KEY_PCM_ENCODING)) format.getInteger(MediaFormat.KEY_PCM_ENCODING) else AudioFormat.ENCODING_PCM_16BIT
        require(channels in 1..16 && rate in 8000..384000)
        require(encoding == AudioFormat.ENCODING_PCM_16BIT || encoding == AudioFormat.ENCODING_PCM_FLOAT)
        val floats = encoding == AudioFormat.ENCODING_PCM_FLOAT
        bytes.order(ByteOrder.LITTLE_ENDIAN)
        var full: FloatArray? = null
        while (bytes.remaining() >= channels * (if (floats) 4 else 2)) {
            repeat(channels) { sum += if (floats) bytes.float else bytes.short / 32768f }
            frames++
            phase += VoiceRate
            if (phase < rate) continue
            val sample = sum / (channels * frames)
            while (phase >= rate) {
                buffer[count++] = sample
                phase -= rate
                if (count == Window) {
                    full = buffer
                    buffer = FloatArray(Window)
                    count = 0
                }
            }
            frames = 0
            sum = 0f
        }
        return full
    }
}
