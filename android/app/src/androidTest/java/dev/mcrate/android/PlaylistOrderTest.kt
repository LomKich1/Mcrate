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
