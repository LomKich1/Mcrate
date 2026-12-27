package dev.mcrate.android

import android.content.Intent
import androidx.compose.ui.test.*
import androidx.compose.ui.test.junit4.v2.createAndroidComposeRule
import androidx.test.ext.junit.runners.AndroidJUnit4
import kotlinx.coroutines.runBlocking
import org.json.JSONObject
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

@RunWith(AndroidJUnit4::class)
class PlaylistShareTest {
    @get:Rule val compose = createAndroidComposeRule<MainActivity>()
    private val first = Song("soundcloud:34567", "Один, два", "Автор", "https://i1.sndcdn.com/art.jpg", 152000, "Альбом", "144")
    private val second = Song("youtube-music:abCD_12-Xyz", "Second", "Band", null, 94200)

    @Test
    fun exportedJsonOmitsLocalPathsAndRejectsUntrustedIds() {
        val local = Song("local:content://private/music", "Трек", "Автор", "file:///private/cover", 122000)
        val bytes = PlaylistFile("Дорога", listOf(first, local, second)).encode()
        check("private" !in bytes.decodeToString())
        val restored = PlaylistFile.decode(bytes)
        check(restored.songs == listOf(first, local.copy(id = "", cover = null), second))
        val json = JSONObject(bytes.decodeToString())
        val track = json.getJSONArray("tracks").getJSONObject(0)
        track.put("cover", "https://example.org/image")
        check(PlaylistFile.decode(json.toString().toByteArray()).songs.first().cover == null)
        track.put("id", "local:content://untrusted/file")
        check(runCatching { PlaylistFile.decode(json.toString().toByteArray()) }.isFailure)
        check(runCatching { PlaylistFile.decode("{}".toByteArray()) }.isFailure)
    }

    @Test
    fun shareAndOpenCreateNewPlaylistWithOriginalOrder() = with(compose) {
        check(activity.packageName == "dev.mcrate.android.smoke")
        val app = activity.application as McrateApplication
        val name = "Тест ${System.nanoTime()}"
        val data = PlaylistFile(name, listOf(first, second, first))
        val send = app.playlistIntent(data)
        val uri = checkNotNull(send.playlistUri())
        check(send.flags and Intent.FLAG_GRANT_READ_URI_PERMISSION != 0)
        check(runBlocking { PlaylistFile.decode(app.readTrackList(uri)) } == data)
        val view = Intent(Intent.ACTION_VIEW).setDataAndType(uri, "application/json").setPackage(app.packageName)
        check(view.resolveActivity(app.packageManager) != null && send.setPackage(app.packageName).resolveActivity(app.packageManager) != null)
        runOnUiThread { activity.startActivity(send) }
        waitUntil(5000) { onAllNodesWithText("Новый плейлист").fetchSemanticsNodes().isNotEmpty() }
        onNodeWithText("Отмена").performClick()
        check(app.library.value.playlists.none { it.title == name })
        runOnUiThread { activity.startActivity(view) }
        waitUntil(5000) { onAllNodesWithText("Создать").fetchSemanticsNodes().isNotEmpty() }
        onNodeWithText("Создать").performClick()
        waitUntil(5000) { app.library.value.playlists.any { it.title == name } }
        val created = app.library.value.playlists.single { it.title == name }
        check(created.songs.map { it.id } == listOf(first.id, second.id))
        app.deletePlaylist(checkNotNull(created.id))
        Unit
    }
}
