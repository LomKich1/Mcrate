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

    /// Только метаданные: не запрашивает аудио и не меняет очередь. Допускается отказ одного сервиса.
    @Test
    fun searchContinuesWithoutReplacingVisibleResults() {
        assumeTrue(InstrumentationRegistry.getArguments().getString("pages") == "true")
        check(context.packageName == "dev.mcrate.android.smoke")
        instrumentation.runOnMainSync { app.searchTracks("Vivaldi", "all") }
        waitFor("Таймаут первой страницы") { !app.search.value.loading }
        val before = app.search.value
        check(before.tracks.isNotEmpty() && before.suggestions.isNotEmpty())
        val counts = before.tracks.groupingBy { it.source }.eachCount()
        android.util.Log.i("McrateSearchTest", "Первая страница: $counts, ошибка: ${before.error}")
        // Если второй сервис опоздал, он дополняет уже видимый список без перестановки строк.
        check(before.tracks.distinctBy { it.id }.size == before.tracks.size)
        instrumentation.runOnMainSync {
            check(app.searchCoordinator.autoLoadMore && app.searchCoordinator.canLoadMore())
            app.searchCoordinator.loadMore()
        }
        waitFor("Таймаут продолжения") { !app.search.value.loading }
        val after = app.search.value.tracks
        println("Страницы поиска: ${before.tracks.size} → ${after.size}, источники: ${after.groupingBy { it.source }.eachCount()}")
        assertTrue(after.size > before.tracks.size)
        assertEquals(before.tracks, after.take(before.tracks.size))
        assertEquals(after.size, after.distinctBy { it.id }.size)
    }

    @Test
    fun titleBeforeArtistAndRapidReplacement() {
        assumeTrue(InstrumentationRegistry.getArguments().getString("pages") == "true")
        check(context.packageName == "dev.mcrate.android.smoke")
        for (text in listOf("Кино Группа крови", "Группа крови — Кино", "группа крови кино")) {
            instrumentation.runOnMainSync {
                app.searchTracks("устаревший запрос", "all")
                app.searchTracks(text, "all")
            }
            waitFor("Таймаут поиска") { !app.search.value.loading }
            val state = app.search.value
            check(state.query == text)
            val hits = state.tracks.filter { song ->
                val label = "${song.artist} ${song.title}".lowercase()
                listOf("кино", "группа", "крови").all { it in label }
            }
            android.util.Log.i("McrateSearchTest", "$text: совпадения ${hits.groupingBy { it.source }.eachCount()}, ошибка: ${state.error}")
            check(hits.isNotEmpty()) { "Не найден трек: $text, ${state.error}" }
        }
    }

    /// Проверяем только публичные метаданные каталога. Потоки аудио не открываются.
    @Test
    fun artistCatalogMetadata() {
        assumeTrue(InstrumentationRegistry.getArguments().getString("artist") == "true")
        check(context.packageName == "dev.mcrate.android.smoke")
        instrumentation.runOnMainSync { app.searchTracks("NCS", "soundcloud") }
        waitFor("Таймаут поиска исполнителя") { !app.search.value.loading }
        val ids = app.search.value.tracks.filter { it.source == "soundcloud" }.mapNotNull { it.artistId }
            .groupingBy { it }.eachCount().entries.sortedByDescending { it.value }.map { it.key }
        check(ids.isNotEmpty())
        kotlinx.coroutines.runBlocking {
            for (id in ids.take(4)) {
                val releases = app.artistReleases(id)
                println("Релизов в каталоге: ${releases.size}")
                val release = releases.filter { it.count in 1u..50u }.maxByOrNull { it.count } ?: continue
                val popular = app.artistTracks(id, true)
                val tracks = app.artistTracks(id, false)
                val album = app.releaseTracks(checkNotNull(release.id))
                println("Популярные: ${popular.size}, релизы: ${releases.size}, все: ${tracks.size}, в релизе: ${album.size}")
                check(popular.isNotEmpty() && tracks.isNotEmpty() && album.isNotEmpty())
                check(tracks.distinctBy { it.id }.size == tracks.size)
                return@runBlocking
            }
            error("Нет исполнителя с релизами среди первых четырёх результатов")
        }
    }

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
        val deadline = SystemClock.elapsedRealtime() + 75000
        while (SystemClock.elapsedRealtime() < deadline) {
            var done = false
            instrumentation.runOnMainSync { done = condition() }
            if (done) return
            SystemClock.sleep(120)
        }
        fail(message)
    }
}
