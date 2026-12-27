package dev.mcrate.android

import android.content.ComponentName
import android.os.SystemClock
import androidx.media3.session.MediaController
import androidx.media3.session.SessionToken
import androidx.test.core.app.ActivityScenario
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import org.junit.Assert.*
import org.junit.Assume.assumeTrue
import org.junit.Test
import org.junit.runner.RunWith
import java.util.concurrent.TimeUnit

/** Отдельный сетевой прогон, без изменения громкости устройства и без вывода адресов в отчёт. */
@RunWith(AndroidJUnit4::class)
class OnlineTest {
    private val instrumentation = InstrumentationRegistry.getInstrumentation()
    private val context = instrumentation.targetContext
    private val app get() = context.applicationContext as McrateApplication

    @Test
    fun catalogToMutedPlayer() {
        assumeTrue(InstrumentationRegistry.getArguments().getString("live") == "true")
        check(context.packageName == "dev.mcrate.android.smoke")
        ActivityScenario.launch(MainActivity::class.java).use { screen ->
            val token = SessionToken(context, ComponentName(context, PlaybackService::class.java))
            val future = MediaController.Builder(context, token).setApplicationLooper(context.mainLooper).buildAsync()
            val player = future.get(10, TimeUnit.SECONDS)
            try {
                screen.onActivity { player.volume = 0f }
                waitFor("Не удалось выключить звук тестового плеера") { player.volume == 0f }
                for (source in listOf("youtube", "soundcloud")) {
                    screen.onActivity { app.searchTracks("Beethoven Moonlight Sonata", source) }
                    waitFor("Таймаут поиска $source") { !app.search.value.loading }
                    val results = app.search.value.tracks
                    println("$source: ${results.size} результатов")
                    assertTrue("$source: ${app.search.value.error}", results.isNotEmpty())
                    assertTrue(results.all { it.source == source })
                }
                val song = app.search.value.tracks.first()
                if (app.library.value.likes.none { it.id == song.id }) screen.onActivity { app.toggleLike(song) }
                waitFor("Лайк не записан") { app.library.value.likes.any { it.id == song.id } }
                screen.onActivity { app.play(song) }
                waitFor("Нет воспроизведения SoundCloud") {
                    player.playerError != null || (player.isPlaying && player.currentPosition > 350)
                }
                screen.onActivity { assertNull("Ошибка Media3: ${app.message.value}", player.playerError?.errorCode) }
                assertEquals(song.id, app.library.value.history.firstOrNull()?.id)
                screen.onActivity { player.pause(); app.toggleLike(song) }
                waitFor("Лайк не снят") { app.library.value.likes.none { it.id == song.id } }
            } finally {
                instrumentation.runOnMainSync { player.stop(); player.release() }
            }
        }
    }

    private fun waitFor(message: String, condition: () -> Boolean) {
        val deadline = SystemClock.elapsedRealtime() + 50000
        while (SystemClock.elapsedRealtime() < deadline) {
            var done = false
            instrumentation.runOnMainSync { done = condition() }
            if (done) return
            SystemClock.sleep(120)
        }
        fail(message)
    }
}
