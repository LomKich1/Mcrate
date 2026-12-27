package dev.mcrate.android

import androidx.activity.compose.setContent
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.runtime.*
import androidx.compose.ui.test.*
import androidx.compose.ui.test.junit4.v2.createAndroidComposeRule
import androidx.compose.ui.unit.dp
import org.junit.Rule
import org.junit.Test

class LikeMotionTest {
    @get:Rule val compose = createAndroidComposeRule<MainActivity>()
    private val a = Song("soundcloud:11", "Первый", "Автор", null, 86000)
    private val b = a.copy(id = "soundcloud:12", title = "Второй")
    private var songs by mutableStateOf(listOf(a))

    private fun show(reduced: Boolean) = with(compose) {
        val app = activity.application as McrateApplication
        runOnUiThread {
            activity.setContent {
                CompositionLocalProvider(LocalReduceMotion provides reduced) {
                    val music = Music(app, LibraryState(likes = songs), Playback(), null, songs.mapTo(hashSetOf()) { it.id })
                    Box { CollectionPage(music, rememberLazyListState(), PaddingValues(0.dp), PageActions({}, {}, {}), CollectionKind.Likes) }
                }
            }
        }
        onNodeWithText(a.title).assertIsDisplayed()
    }

    @Test fun revealCollapseAndDust() = with(compose) {
        show(false)
        fun top() = onNodeWithText(a.title).fetchSemanticsNode().boundsInRoot.top
        val start = top()
        mainClock.autoAdvance = false
        runOnIdle { songs = listOf(b, a) }
        mainClock.advanceTimeBy(80)
        val middle = top()
        mainClock.advanceTimeBy(500)
        val full = top()
        check(middle > start && middle < full) { "$start, $middle, $full" }
        runOnIdle { songs = listOf(a) }
        mainClock.advanceTimeBy(48)
        waitUntil(3000) {
            mainClock.advanceTimeByFrame()
            onAllNodesWithTag("likeDust").fetchSemanticsNodes().isNotEmpty()
        }
        mainClock.advanceTimeBy(144)
        check(top() in (start + 1)..(full - 1))
        mainClock.advanceTimeBy(240)
        check(top() == start)
        onNodeWithTag("likeDust").assertIsDisplayed()
        mainClock.advanceTimeBy(700)
        onNodeWithTag("likeDust").assertDoesNotExist()
        onNodeWithText(b.title).assertDoesNotExist()
        mainClock.autoAdvance = true
    }

    @Test fun reducedMotionSkipsTransitions() = with(compose) {
        show(true)
        mainClock.autoAdvance = false
        runOnIdle { songs = listOf(b) }
        mainClock.advanceTimeByFrame()
        onNodeWithText(a.title).assertDoesNotExist()
        onNodeWithText(b.title).assertIsDisplayed()
        onNodeWithTag("likeDust").assertDoesNotExist()
        mainClock.autoAdvance = true
    }
}
