package dev.mcrate.android

import androidx.activity.compose.setContent
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.runtime.*
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.test.*
import androidx.compose.ui.test.junit4.v2.createAndroidComposeRule
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.runBlocking
import org.junit.Rule
import org.junit.Test
import java.util.UUID

class PlaylistOrderTest {
    @get:Rule val compose = createAndroidComposeRule<MainActivity>()

    @Test fun favoriteCardDoesNotChangeIndividualLikes() = with(compose) {
        check(activity.packageName == "dev.mcrate.android.smoke")
        val app = activity.application as McrateApplication
        val title = UUID.randomUUID().toString()
        val songs = (71..73).map { Song("soundcloud:$it", "Песня $it", "Автор", null, 60000) }
        runBlocking { app.saveImport(null, title, songs.map { it.info() }) }
        waitUntil(5000) { app.library.value.playlists.any { it.title == title } }
        val mix = app.library.value.playlists.first { it.title == title }
        val showLikes = mutableStateOf(false)
        try {
            runOnUiThread { activity.setContent {
                val data by app.library.collectAsState()
                val music = Music(app, data, Playback(), null, emptySet())
                if (showLikes.value) CollectionPage(music, androidx.compose.foundation.lazy.rememberLazyListState(),
                    PaddingValues(0.dp), PageActions({}, {}, {}), CollectionKind.Likes)
                else DetailPage(music, Detail(CollectionKind.Lists, mix), PaddingValues(0.dp))
            } }
            fun choose(label: String) {
                onNodeWithContentDescription("Плейлист в Любимых").performClick()
                onNodeWithText(label).performClick()
            }
            choose("Добавить плейлист одной карточкой")
            waitUntil(5000) { mix.id in app.library.value.favoritePlaylists }
            runOnIdle { showLikes.value = true }
            onNodeWithText(title).assertIsDisplayed()
            onNodeWithText("Песня 71").assertDoesNotExist()
            runOnIdle { showLikes.value = false }
            choose("Добавить все треки отдельно")
            waitUntil(5000) { app.library.value.likes.take(3).map { it.id } == songs.map { it.id } }
            choose("Убрать карточку плейлиста")
            waitUntil(5000) { mix.id !in app.library.value.favoritePlaylists }
            check(app.library.value.likes.take(3).map { it.id } == songs.map { it.id })
        } finally {
            app.deletePlaylist(mix.id!!)
            songs.filter { song -> app.library.value.likes.any { it.id == song.id } }.forEach(app::toggleLike)
        }
    }

    @Test fun holdDragAndSave() = with(compose) {
        check(activity.packageName == "dev.mcrate.android.smoke")
        val app = activity.application as McrateApplication
        val title = UUID.randomUUID().toString()
        val songs = (1..3).map { Song("soundcloud:$it", "Песня $it", "Автор", null, 60000) }
        runBlocking { app.saveImport(null, title, songs.map { it.info() }) }
        waitUntil(5000) { app.library.value.playlists.any { it.title == title } }
        val mix = app.library.value.playlists.first { it.title == title }
        try {
            runOnUiThread { activity.setContent {
                val data by app.library.collectAsState()
                DetailPage(Music(app, data, Playback(), null, emptySet()), Detail(CollectionKind.Lists, mix), PaddingValues(0.dp))
            } }
            onNodeWithText("Песня 1").performTouchInput { longClick() }
            val handle = onNodeWithContentDescription("Переместить Песня 1", useUnmergedTree = true)
            val distance = onNodeWithContentDescription("Переместить Песня 3", useUnmergedTree = true).fetchSemanticsNode().boundsInRoot.center.y -
                handle.fetchSemanticsNode().boundsInRoot.center.y
            handle.performTouchInput { swipe(center, center + Offset(0f, distance), 550) }
            waitUntil(5000) { app.library.value.playlists.first { it.id == mix.id }.songs.map { it.id } == listOf("soundcloud:2", "soundcloud:3", "soundcloud:1") }
            onNodeWithText("Готово").performClick()
            handle.assertDoesNotExist()
        } finally { app.deletePlaylist(mix.id!!) }
        Unit
    }
}
