package dev.mcrate.android

import android.content.ComponentName
import android.content.Context
import android.os.SystemClock
import androidx.core.content.FileProvider
import androidx.media3.common.Player
import androidx.media3.session.MediaController
import androidx.media3.session.SessionToken
import androidx.test.core.app.ActivityScenario
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.flow.first
import org.junit.Test
import org.junit.runner.RunWith
import uniffi.mcrate_ffi.MusicLibrary
import uniffi.mcrate_ffi.SongInfo
import java.io.File
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.util.concurrent.TimeUnit

@RunWith(AndroidJUnit4::class)
class PlaybackTest {
    private val instrumentation = InstrumentationRegistry.getInstrumentation()
    private val context = instrumentation.targetContext

    @Test
    @androidx.annotation.OptIn(androidx.media3.common.util.UnstableApi::class)
    fun batchSkipsDuplicatesAndSurvivesCacheClear() {
        check(context.packageName == "dev.mcrate.android.smoke")
        val app = context.applicationContext as McrateApplication
        val songs = List(6) { wave(context, "batch-${java.util.UUID.randomUUID()}", 1).song() }
        runBlocking { app.offline.ready() }
        instrumentation.runOnMainSync { app.offline.saveAll("test", songs + songs) }
        await { app.offline.batch.value == null && app.library.value.downloaded.count { it.id in songs.map(Song::id) } == songs.size }
        check(PlaybackCache(app).clear() != null)
        for (song in songs) check(app.offlineFile(song.id)?.length() == 32044L)
    }

    @Test
    fun trackDurationDoesNotGrowWithBuffer() {
        val metadata = androidx.media3.common.MediaMetadata.Builder().setDurationMs(240000L).build()
        val playback = Playback(item = androidx.media3.common.MediaItem.Builder().setMediaMetadata(metadata).build())
        for (partial in listOf(-1L, 10000L, 45000L, 200000L)) {
            check(playback.trackDuration(null, partial) == 240000L)
            check(Playback().trackDuration(240000L, partial) == 240000L)
            check(Playback().trackDuration(0L, partial) == partial)
        }
    }

    @Test
    fun batchRefillsAndStopsWithoutStartingMore() = runBlocking {
        val gate = kotlinx.coroutines.CompletableDeferred<Unit>()
        val started = mutableListOf<Int>()
        var active = 0
        var peak = 0
        downloadPool((1..20).toList(), { started.size < 6 }) { item ->
            started.add(item)
            peak = maxOf(peak, ++active)
            if (item == 6) gate.complete(Unit)
            if (item == 1) kotlinx.coroutines.withTimeout(2000) { gate.await() } else kotlinx.coroutines.yield()
            active--
        }
        check(peak == 4 && started == (1..6).toList() && active == 0)
    }

    @Test
    fun playsDocumentsAndPersistsAutomaticTransition() {
        check(context.packageName == "dev.mcrate.android.smoke") { "Запускайте через -SmokeTest" }
        val tracks = listOf(wave(context, "one", 2), wave(context, "two", 5))
        val app = context.applicationContext as McrateApplication
        runBlocking { app.addDocuments(tracks); app.offline.ready() }
        val original = tracks.first().song()
        instrumentation.runOnMainSync { app.offline.save(original) }
        await { app.offlineFile(original.id)?.length() == 64044L && app.library.value.downloaded.any { it.id == original.id } }
        ActivityScenario.launch(MainActivity::class.java).use { screen ->
            val token = SessionToken(context, ComponentName(context, PlaybackService::class.java))
            val future = MediaController.Builder(context, token).setApplicationLooper(context.mainLooper).buildAsync()
            val player = future.get(10, TimeUnit.SECONDS)
            try {
                // Имитируем выбор в выдаче: заменяем произвольную старую очередь целым списком.
                await { player.mediaItemCount >= 2 }
                val selected = listOf(tracks[1], tracks[0], tracks[1])
                val start = 1
                screen.onActivity { app.playList(selected.map { it.song() }, start) }
                await { player.isPlaying && player.mediaItemCount == selected.size && player.currentMediaItemIndex == start &&
                    player.currentMediaItem?.mediaId == tracks.first().id }
                instrumentation.runOnMainSync { check(player.currentMediaItem?.mediaMetadata?.durationMs == 2000L) }
                screen.moveToState(androidx.lifecycle.Lifecycle.State.CREATED)
                await { player.currentMediaItemIndex == start && player.volume in .1f.. .95f }
                instrumentation.runOnMainSync { player.pause() }
                await { !player.isPlaying }
                SystemClock.sleep(1000)
                instrumentation.runOnMainSync {
                    check(player.currentMediaItemIndex == start && player.volume in .05f.. .95f)
                    player.play()
                }
                await { player.isPlaying && player.currentMediaItemIndex == start + 1 }
                // Вторая дека уже играла во время затухания первой, а не стартовала с нуля.
                instrumentation.runOnMainSync { check(player.currentPosition >= 350L) { "Без перекрытия: ${player.currentPosition}" } }
                runBlocking {
                    kotlinx.coroutines.withTimeout(3500) {
                        AudioLevels.levels.first { peaks -> peaks.size == 40 && peaks.any { it in .025f.. .04f } }
                    }
                }
                instrumentation.runOnMainSync { player.pause() }
                await { !player.isPlaying && AudioLevels.levels.value.all { it == 0f } }
                val deadline = SystemClock.elapsedRealtime() + 3000
                while (SystemClock.elapsedRealtime() < deadline) {
                    val persisted = MusicLibrary.open(context.filesDir.path).use {
                        val state = it.playlist()
                        state.position == (start + 1).toUInt() && state.tracks == selected &&
                            it.collection().history.take(2) == tracks.reversed()
                    }
                    if (persisted) return
                    SystemClock.sleep(50)
                }
                error("Переход не сохранился в Rust-очереди")
            } finally {
                instrumentation.runOnMainSync { player.stop(); player.release() }
            }
        }
    }

    private fun await(condition: () -> Boolean) {
        val deadline = SystemClock.elapsedRealtime() + 10000
        while (SystemClock.elapsedRealtime() < deadline) {
            var ready = false
            instrumentation.runOnMainSync { ready = condition() }
            if (ready) return
            SystemClock.sleep(50)
        }
        error("Media3 не перешёл в ожидаемое состояние")
    }

    /** WAV PCM, моно, 16 бит. Тест не трогает общую медиатеку и не требует аудиофайлов в Git. */
    internal fun wave(context: Context, name: String, seconds: Int): SongInfo {
        val rate = 16000
        val size = rate * 2 * seconds
        val data = ByteBuffer.allocate(44 + size).order(ByteOrder.LITTLE_ENDIAN)
        data.put("RIFF".toByteArray()).putInt(36 + size).put("WAVEfmt ".toByteArray())
        data.putInt(16).putShort(1).putShort(1).putInt(rate).putInt(rate * 2).putShort(2).putShort(16)
        data.put("data".toByteArray()).putInt(size)
        // Тихий тон с известным пиком 1/32, разделённый паузами.
        if (name == "two") repeat(size / 2) { i ->
            val sample = if ((i / 4000) % 2 == 0) 1024 * kotlin.math.sin(i * 440 * 2.0 * Math.PI / rate) else 0.0
            data.putShort(sample.toInt().toShort())
        }
        val file = File(context.cacheDir, "fixtures/$name.wav")
        file.parentFile!!.mkdirs()
        file.writeBytes(data.array())
        val uri = FileProvider.getUriForFile(context, "${context.packageName}.fixtures", file)
        return SongInfo("local:$uri", name, "", null, seconds * 1000L, null, null, emptyList())
    }
}
