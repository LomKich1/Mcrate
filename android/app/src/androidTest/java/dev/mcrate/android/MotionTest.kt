package dev.mcrate.android

import androidx.activity.compose.setContent
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.darkColorScheme
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.mutableStateOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.toPixelMap
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.test.*
import androidx.compose.ui.test.junit4.v2.createAndroidComposeRule
import androidx.compose.ui.unit.dp
import androidx.media3.exoplayer.ExoPlayer
import androidx.test.ext.junit.runners.AndroidJUnit4
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

@RunWith(AndroidJUnit4::class)
class MotionTest {
    @get:Rule val compose = createAndroidComposeRule<MainActivity>()

    @Test
    fun backSwipeKeepsReleaseSpeed() = with(compose) {
        val slow = SettingsMotion(true)
        val fast = SettingsMotion(true)
        val returning = SettingsMotion(true)
        mainClock.autoAdvance = false
        try {
            runOnUiThread {
                for (motion in listOf(slow, fast)) motion.move(.4f)
                check(slow.release(0f, 1000))
                check(fast.release(9000f, 1000))
                returning.move(.25f)
                check(!returning.release(-3000f, 1000))
                activity.setContent {
                    androidx.compose.runtime.LaunchedEffect(Unit) { slow.settle(false, false) }
                    androidx.compose.runtime.LaunchedEffect(Unit) { fast.settle(false, false) }
                    androidx.compose.runtime.LaunchedEffect(Unit) { returning.settle(true, false) }
                }
            }
            mainClock.advanceTimeBy(64)
            runOnIdle {
                check(fast.shown < slow.shown - .06f) { "Быстрый: ${fast.shown}, медленный: ${slow.shown}" }
                check(returning.shown > .75f)
            }
            mainClock.advanceTimeBy(600)
            runOnIdle { check(fast.shown == 0f && slow.shown == 0f && returning.shown == 1f) }
        } finally { mainClock.autoAdvance = true }
    }

    @Test
    fun downloadMovesFromTrayToRingAndFollowsBusyTrack() = with(compose) {
        check(activity.packageName == "dev.mcrate.android.smoke")
        val busy = kotlinx.coroutines.flow.MutableStateFlow(setOf("first"))
        val scope = kotlinx.coroutines.MainScope()
        val visuals = runOnUiThread { DownloadVisuals(scope, busy) }
        mainClock.autoAdvance = false
        try {
            runOnUiThread {
                activity.setContent {
                    Row(Modifier.background(Color.Black)) {
                        for (id in listOf("first", "second")) Box(Modifier.size(96.dp)) {
                            visuals[id]?.let { DownloadOverlay(id, it, Modifier.fillMaxSize()) }
                        }
                    }
                }
            }
            fun frame() = onNodeWithTag("download:first").captureToImage().toPixelMap()
            mainClock.advanceTimeBy(750)
            onNodeWithTag("download:second").assertDoesNotExist()
            val tray = frame()
            check(tray[tray.width / 2, (tray.height * .677f).toInt()].red > .8f)
            mainClock.advanceTimeBy(1000)
            val ring = frame()
            check(ring[ring.width / 2, (ring.height * .677f).toInt()].red < .2f)
            mainClock.advanceTimeBy(250)
            val rotated = frame()
            check((0 until ring.width).any { x -> (0 until ring.height).any { y -> ring[x, y] != rotated[x, y] } })
            runOnUiThread { busy.value = setOf("second") }
            mainClock.advanceTimeBy(320)
            onNodeWithTag("download:second").assertIsDisplayed()
            waitUntil(2000) { visuals["first"] == null }
            mainClock.advanceTimeBy(32)
            onNodeWithTag("download:first").assertDoesNotExist()
        } finally {
            runOnUiThread { activity.setContent {}; scope.coroutineContext[kotlinx.coroutines.Job]?.cancel() }
            mainClock.autoAdvance = true
        }
    }

    @Test
    fun recentlyPlayedExpandsTheNextCover() = with(compose) {
        check(activity.packageName == "dev.mcrate.android.smoke")
        val songs = List(10) { Song("local:content://fixture/$it", "Песня $it", "Автор", null, 2000L) }
        val app = activity.application as McrateApplication
        val music = Music(app, LibraryState(history = songs), Playback(), null, emptySet())
        runOnUiThread {
            activity.setContent {
                Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
                    Box(Modifier.width(350.dp)) { RecentCarousel(songs, music) }
                }
            }
        }
        onNodeWithText("Песня 0").assertIsDisplayed()
        onNodeWithTag("recentShelf").performTouchInput {
            swipe(percentOffset(.76f, .5f), percentOffset(.38f, .5f), 350)
        }
        onNodeWithText("Песня 1").assertIsDisplayed()
        onNodeWithText("Песня 0").assertIsNotDisplayed()
        Unit
    }

    @Test
    fun hintsCollapseAfterEditing() = with(compose) {
        check(activity.packageName == "dev.mcrate.android.smoke")
        val hints = mutableStateOf(listOf("Тест 1", "Тест 2", "Тест 3"))
        runOnUiThread { activity.setContent { Column { SearchHints(hints.value) {} } } }
        val panel = onNodeWithTag("searchHints")
        val height = panel.fetchSemanticsNode().boundsInRoot.height
        mainClock.autoAdvance = false
        try {
            runOnUiThread { hints.value = emptyList() }
            mainClock.advanceTimeBy(112)
            val middle = panel.fetchSemanticsNode().boundsInRoot.height
            check(middle > 0 && middle < height) { "Нет промежуточной высоты: $middle из $height" }
            mainClock.advanceTimeBy(280)
            panel.assertDoesNotExist()
        } finally { mainClock.autoAdvance = true }
        Unit
    }

    /// На углах кнопки не бывает пиктограммы. Считаем площадь фона, а не значение аниматора.
    @Test
    fun playButtonMorphsBothWays() = with(compose) {
        check(activity.packageName == "dev.mcrate.android.smoke")
        val player = runOnUiThread { ExoPlayer.Builder(activity).build() }
        val active = mutableStateOf(false)
        val glass = mutableStateOf(false)
        try {
            runOnUiThread {
                activity.setContent {
                    CompositionLocalProvider(LocalGlass provides glass.value) {
                        MaterialTheme(colorScheme = darkColorScheme(primary = Color.White, surface = Color.Black)) {
                            Backdrop(content = {}) {
                                Box(Modifier.align(Alignment.Center).size(76.dp).background(Color.Black).testTag("shape")) {
                                    PlayButton(player, Playback(active = active.value), true)
                                }
                            }
                        }
                    }
                }
            }
            fun area(): Int {
                val image = onNodeWithTag("shape").captureToImage().toPixelMap()
                var n = 0
                for (y in 0 until image.height / 4) for (x in 0 until image.width / 4) if (image[x, y].red > .5f) n++
                return n
            }
            for (mode in listOf(false, true)) {
                runOnIdle { glass.value = mode }
                val circle = area()
                mainClock.autoAdvance = false
                runOnUiThread { active.value = true }
                mainClock.advanceTimeBy(224)
                val forward = area()
                mainClock.advanceTimeBy(340)
                val square = area()
                runOnUiThread { active.value = false }
                mainClock.advanceTimeBy(224)
                val reverse = area()
                mainClock.advanceTimeBy(340)
                val end = area()
                check(forward in (circle + 1) until square && reverse in (circle + 1) until square && end == circle) {
                    "Стекло=$mode, площадь угла $circle → $forward → $square → $reverse → $end"
                }
                mainClock.autoAdvance = true
            }
        } finally {
            mainClock.autoAdvance = true
            runOnUiThread { activity.setContent {}; player.release() }
        }
    }
}
