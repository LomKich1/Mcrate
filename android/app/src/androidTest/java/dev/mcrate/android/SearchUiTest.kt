package dev.mcrate.android

import androidx.activity.compose.setContent
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.ui.test.*
import androidx.compose.ui.test.junit4.v2.createAndroidComposeRule
import androidx.test.ext.junit.runners.AndroidJUnit4
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import uniffi.mcrate_ffi.CloudProfile

@RunWith(AndroidJUnit4::class)
class SearchUiTest {
    @get:Rule val compose = createAndroidComposeRule<MainActivity>()

    @Test
    fun recentItemsSurviveReloadAndCanBeRemoved() = with(compose) {
        check(activity.packageName == "dev.mcrate.android.smoke")
        val prefs = activity.getSharedPreferences("recent-fixture", 0)
        prefs.edit().clear().apply()
        val song = Song("soundcloud:111", "First", "Test", null, 2300, artistId = "22", genres = listOf("Pop"))
        val page = ArtistPage(song.copy(id = "youtube-music:aB_123-xYz0"))
        val history = RecentSearches(prefs)
        history.record("query"); history.record(song); history.record(page, null); history.record(" QUERY ")
        val restored = RecentSearches(prefs)
        check(restored.entries.map { it.title } == listOf("QUERY", "Test", "First"))
        check(restored.entries[1].artist == page && restored.entries.last().song == song)
        restored.remove(restored.entries[1])
        check(RecentSearches(prefs).entries.size == 2)
    }

    @Test
    fun profilesPreserveServiceAndPreferRealAvatar() {
        val song = Song("soundcloud:111", "First", "Test", null, 2300, artistId = "22")
        val video = song.copy(id = "youtube-music:aB_123-xYz0", artistId = null)
        val matches = artistMatches("test", listOf(CloudProfile("22", "Test", "https://example.org/avatar")),
            listOf(song, song.copy(id = "soundcloud:112"), video))
        check(matches.map { it.page.source } == listOf("soundcloud", "youtube"))
        check(matches.first().avatar == "https://example.org/avatar")
    }

    @Test fun favoritesDownloadsAndHistoryFilterByArtist() = with(compose) {
        val app = activity.application as McrateApplication
        val tracks = listOf(Song("soundcloud:15", "Первый", "Иван", null, 8000), Song("soundcloud:16", "Второй", "Дима", null, 9000))
        val data = LibraryState(likes = tracks, history = tracks + tracks[0], downloaded = tracks)
        val music = Music(app, data, Playback(), null, tracks.map { it.id }.toSet())
        for (kind in listOf(CollectionKind.Likes, CollectionKind.Downloads, CollectionKind.History)) {
            runOnUiThread {
                activity.setContent {
                    CollectionPage(music, androidx.compose.foundation.lazy.rememberLazyListState(), PaddingValues(), PageActions({}, {}, {}), kind)
                }
            }
            onNode(hasSetTextAction()).performTextReplacement("ДИМА")
            onNodeWithText("Первый").assertDoesNotExist()
            onNodeWithText("Второй").assertExists()
            onNodeWithContentDescription("Очистить").performClick()
            onAllNodesWithText("Первый").assertCountEquals(if (kind == CollectionKind.History) 2 else 1)
        }
    }

    @Test fun playlistFilterStaysLocalAndCanBeCleared() = with(compose) {
        val app = activity.application as McrateApplication
        val songs = listOf(Song("soundcloud:15", "Полёт", "Первый", null, 8000), Song("soundcloud:16", "Ветер", "Второй", null, 9000))
        val before = app.searchCoordinator.state.value.query
        runOnUiThread {
            activity.setContent {
                val music = Music(app, LibraryState(), Playback(), null, emptySet())
                DetailPage(music, Detail(CollectionKind.Lists, Mix("Фильтр", songs)), PaddingValues())
            }
        }
        val field = onNode(hasSetTextAction())
        field.performTextInput("ПОЛЕТ первый")
        onNodeWithText("Полёт").assertExists()
        onNodeWithText("Ветер").assertDoesNotExist()
        field.performTextReplacement("нет совпадений")
        onNodeWithText("Ничего не найдено").assertExists()
        onNodeWithContentDescription("Закрыть поиск").performClick()
        onNodeWithText("Ветер").assertExists()
        check(app.searchCoordinator.state.value.query == before)
    }

    @Test
    fun focusShowsHistoryAndGenreStartsFilteredSearch() = with(compose) {
        check(activity.packageName == "dev.mcrate.android.smoke")
        val search = (activity.application as McrateApplication).searchCoordinator
        val song = Song("soundcloud:500", "Recent fixture", "Singer", null, 12300)
        runOnIdle { search.searchTracks("", "all"); search.history.record(song) }
        onNodeWithContentDescription("Поиск").performClick()
        onNodeWithText("Жанры и настроения").assertIsDisplayed()
        onNodeWithText("Трек или исполнитель").performClick()
        onNodeWithText("Недавние поиски").assertIsDisplayed()
        onNodeWithText(song.title).assertIsDisplayed()
        runOnUiThread { activity.window.insetsController?.hide(android.view.WindowInsets.Type.ime()) }
        waitForIdle()
        onNodeWithText("Недавние поиски").assertIsDisplayed()
        runOnUiThread { activity.onBackPressedDispatcher.onBackPressed() }
        onNodeWithText("Жанры и настроения").assertIsDisplayed()
        onNodeWithText("Трек или исполнитель").performClick()
        onNodeWithContentDescription("Удалить из поиска: ${song.title}").performClick()
        onNodeWithText(song.title).assertDoesNotExist()
        onNodeWithContentDescription("Закрыть поиск").performClick()
        onNodeWithText("Хип-хоп").performClick()
        onNodeWithText("Исполнители").performClick()
        onNodeWithText("Треки").performClick()
        runOnIdle { check(search.state.value.query == "Hip Hop Rap") }
        onNodeWithContentDescription("Очистить").performClick()
        onNodeWithText("Жанры и настроения").assertIsDisplayed()
        Unit
    }
}
