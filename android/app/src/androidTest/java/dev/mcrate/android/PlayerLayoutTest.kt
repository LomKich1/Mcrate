package dev.mcrate.android

import androidx.activity.compose.setContent
import androidx.compose.foundation.layout.*
import androidx.compose.runtime.mutableStateOf
import androidx.compose.ui.Modifier
import androidx.compose.ui.test.*
import androidx.compose.ui.test.junit4.v2.createAndroidComposeRule
import androidx.compose.ui.unit.dp
import androidx.media3.common.ForwardingPlayer
import androidx.media3.exoplayer.ExoPlayer
import androidx.test.ext.junit.runners.AndroidJUnit4
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import uniffi.mcrate_ffi.LineInfo
import uniffi.mcrate_ffi.SongText
import kotlin.math.abs

@RunWith(AndroidJUnit4::class)
class PlayerLayoutTest {
    @get:Rule val compose = createAndroidComposeRule<MainActivity>()

    @Test
    fun lyricsFollowFromCurrentPosition() = with(compose) {
        check(activity.packageName == "dev.mcrate.android.smoke")
        val lyrics = SongText(List(9) { LineInfo(it * 1000L, "Строка $it") }, false, "test")
        val player = runOnUiThread {
            object : ForwardingPlayer(ExoPlayer.Builder(activity).build()) {
                var time = 0L
                override fun getCurrentPosition() = time
                override fun isPlaying() = true
            }
        }
        try {
            runOnUiThread { activity.setContent { Box(Modifier.size(320.dp)) { LyricLines(lyrics, player) } } }
            fun top(row: Int) = onNodeWithText("Строка $row").fetchSemanticsNode().boundsInRoot.center.y
            val anchor = top(0)
            val start = top(1)
            mainClock.autoAdvance = false
            runOnUiThread { player.time = 1000L }
            mainClock.advanceTimeBy(250)
            val middle = top(1)
            check(middle > anchor && middle < start) { "Строка не прошла промежуточное положение: $anchor, $middle, $start" }
            runOnUiThread { player.time = 2000L }
            mainClock.advanceTimeBy(900)
            check(abs(top(2) - anchor) < 2f)
            runOnUiThread { player.time = 8000L }
            mainClock.advanceTimeBy(150)
            check(abs(top(8) - anchor) < 2f)
        } finally {
            mainClock.autoAdvance = true
            runOnUiThread { activity.setContent {}; player.release() }
        }
    }

    @Test
    fun metadataCannotMoveControls() = with(compose) {
        check(activity.packageName == "dev.mcrate.android.smoke")
        val player = runOnUiThread { ExoPlayer.Builder(activity).build() }
        val song = mutableStateOf(Song("local:content://test", "A", "", null, 5000))
        val app = activity.application as McrateApplication
        try {
            runOnUiThread {
                activity.setContent {
                    val music = Music(app, LibraryState(), Playback(), song.value, emptySet())
                    PlayerOverlay(rememberPlayerMotion(true) {}, music, player) {}
                }
            }
            fun geometry() = listOf("Позиция трека", "Перемешать", "Показать текст").map {
                onNodeWithContentDescription(it).fetchSemanticsNode().boundsInRoot
            }
            val before = geometry()
            runOnIdle { song.value = song.value.copy(title = "Очень длинное название ".repeat(8), artist = "Исполнитель ".repeat(8)) }
            check(geometry() == before)
        } finally { runOnUiThread { activity.setContent {}; player.release() } }
    }
}
