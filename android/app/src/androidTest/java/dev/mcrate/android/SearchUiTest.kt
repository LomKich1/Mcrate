package dev.mcrate.android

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
