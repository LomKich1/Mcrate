package dev.mcrate.android

import androidx.activity.compose.setContent
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.material3.Text
import androidx.compose.ui.test.*
import androidx.compose.ui.test.junit4.v2.createAndroidComposeRule
import androidx.compose.ui.unit.dp
import androidx.test.ext.junit.runners.AndroidJUnit4
import kotlinx.coroutines.runBlocking
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

@RunWith(AndroidJUnit4::class)
class LibraryControlsTest {
    @get:Rule val compose = createAndroidComposeRule<MainActivity>()

    @Test
    fun pullRefreshOnlyAtTop() = with(compose) {
        check(activity.packageName == "dev.mcrate.android.smoke")
        var requests = 0
        runOnUiThread {
            activity.setContent {
                RefreshableList(PaddingValues(top = 80.dp), false, { requests++ }) {
                    items(200) { Text("Строка $it") }
                }
            }
        }
        val list = onNode(hasScrollToIndexAction())
        list.performScrollToIndex(120).performTouchInput { swipeDown() }
        runOnIdle { check(requests == 0) }
        list.performScrollToIndex(0).performTouchInput { swipeDown() }
        runOnIdle { check(requests == 1) }
    }

    @Test
    fun reducedMotionRefreshOnEmptyList() = with(compose) {
        check(activity.packageName == "dev.mcrate.android.smoke")
        val refreshing = androidx.compose.runtime.mutableStateOf(false)
        runOnUiThread {
            activity.setContent {
                androidx.compose.runtime.CompositionLocalProvider(LocalReduceMotion provides true) {
                    RefreshableList(PaddingValues(top = 80.dp), refreshing.value, { refreshing.value = true }) {}
                }
            }
        }
        onNode(hasScrollToIndexAction()).performTouchInput { swipeDown() }
        onNodeWithContentDescription("Загрузка").assertIsDisplayed()
        runOnIdle { refreshing.value = false }
        onNodeWithContentDescription("Загрузка").assertDoesNotExist()
    }

    @Test
    fun onlineMenuOffersPublicTrackLinkAndShare() = with(compose) {
        check(activity.packageName == "dev.mcrate.android.smoke")
        val app = activity.application as McrateApplication
        val song = Song("youtube-music:aB_123-xYz0", "Пример", "Автор", null, 5000)
        val music = Music(app, LibraryState(), Playback(), null, emptySet())
        runOnUiThread { activity.setContent { TrackMenu(music, song, null) } }
        onNodeWithContentDescription("Меню трека Пример").performClick()
        onNodeWithText("Скопировать ссылку").assertIsDisplayed()
        onNodeWithText("Поделиться").assertIsDisplayed()
        check(runBlocking { app.trackLink(song.id) } == "https://music.youtube.com/watch?v=aB_123-xYz0")
    }
}
