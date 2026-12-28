package dev.mcrate.android

import androidx.activity.compose.setContent
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.pager.rememberPagerState
import androidx.compose.runtime.*
import androidx.compose.ui.test.*
import androidx.compose.ui.test.junit4.v2.createAndroidComposeRule
import androidx.compose.ui.unit.dp
import androidx.core.content.FileProvider
import androidx.test.ext.junit.runners.AndroidJUnit4
import java.io.File
import kotlinx.coroutines.runBlocking
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import uniffi.mcrate_ffi.*

@RunWith(AndroidJUnit4::class)
class ImportTest {
    @get:Rule val compose = createAndroidComposeRule<MainActivity>()

    @Test
    fun enterFromPlaylistsValidateLinksAndDismissCredentialPrompt() = with(compose) {
        check(activity.packageName == "dev.mcrate.android.smoke")
        val app = activity.application as McrateApplication
        val music = Music(app, LibraryState(), Playback(), null, emptySet())
        val glass = mutableStateOf(false)
        runOnUiThread {
            activity.setContent {
                CompositionLocalProvider(LocalGlass provides glass.value) {
                    BrowseStack(music, {}, {}, rememberPagerState { 3 }, 100.dp, true, remember { BrowseNavigator() }, dock = {}) { actions, padding ->
                        CollectionPage(music, rememberLazyListState(), padding, actions, CollectionKind.Lists)
                    }
                }
            }
        }
        for (mode in listOf(false, true)) {
            runOnIdle { glass.value = mode }
            onNodeWithText("Создать новый").assertIsDisplayed()
            onNodeWithText("Импорт").performClick()
            onNodeWithText("Плейлист JSON").performScrollTo().assertIsDisplayed()
            onNodeWithText("CSV и другие файлы").performClick()
            onNodeWithText("Выбрать файл со списком").assertIsDisplayed()
            onNodeWithContentDescription("Назад").performClick()
            onNodeWithText("VK Музыка").performScrollTo().performClick()
            onNodeWithTag("importLink").performTextReplacement("https://vk.com.invalid/audio1_2")
            onNodeWithText("Найти совпадения").performScrollTo().performClick()
            onNodeWithText("Нужна полная ссылка", substring = true).assertExists()
            onNodeWithTag("importLink").performScrollTo().performTextReplacement("https://vk.com/audio1_2")
            onNodeWithText("Найти совпадения").performScrollTo().performClick()
            onNodeWithText("Импорт · VK").assertIsDisplayed()
            onNodeWithTag("cloudToken").performTextInput("fabricated-test-value")
            onNodeWithText("Отмена").performClick()
            onNodeWithTag("cloudToken").assertDoesNotExist()
            onNodeWithContentDescription("Назад").performClick()
            onNodeWithTag("importPage").assertDoesNotExist()
            onNodeWithContentDescription("Назад").performClick()
        }
    }

    @Test
    fun exportCardsAndGuestLinksStaySeparate() = with(compose) {
        val source = mutableStateOf<Destination?>(null)
        runOnUiThread { activity.setContent { ImportSources(PaddingValues(0.dp)) { source.value = it } } }
        check(ImportSource.Spotify.exportUrl() == "https://exportify.net/")
        check(ImportSource.File.exportUrl() == null && ImportSource.Mcrate.exportUrl() == null)
        check(ImportSource.entries.count { it.exportUrl()?.startsWith("https://www.tunemymusic.com/transfer/") == true } == 7)
        for (entry in listOf(ImportSource.SoundCloud, ImportSource.Youtube)) {
            onNode(hasText("По ссылке") and hasAnyAncestor(hasText(entry.title))).performScrollTo().performClick()
            runOnIdle { check(source.value == LinkImport(entry)) }
        }
    }

    @Test
    fun documentToRustPreviewAndLocalPlaylist() = with(compose) {
        check(activity.packageName == "dev.mcrate.android.smoke")
        val dir = File(activity.cacheDir, "fixtures/import-${System.nanoTime()}").apply { mkdirs() }
        val file = File(dir, "tracks.csv").apply { writeText("Artist,Track Name\nExample,First\n,Second\nExample,First\nExample,Absent") }
        val uri = FileProvider.getUriForFile(activity, "${activity.packageName}.fixtures", file)
        val bytes = runBlocking { activity.readTrackList(uri) }
        val songs = listOf("First", "Second").map { Song("local:content://fixture/$it", it, "Example", null, 1000).info() }
        val app = activity.application as McrateApplication
        try {
            MusicLibrary.open(dir.path).use { library ->
                library.append(songs)
                val report = OnlineCatalog.open(dir.path).use { catalog -> TransferJob.create().use { job ->
                    catalog.importFile(library, job, "local", file.name, bytes)
                } }
                check(library.collection().playlists.isEmpty() && report.duplicates == 1u && report.missing.size == 1)
                check(report.matches.map { it.confident } == listOf(true, false))
                runOnUiThread {
                    activity.setContent {
                        val scope = rememberCoroutineScope()
                        val session = remember { ImportSession(app, scope) }
                        ImportReview(session, report, emptyList(), PaddingValues(40.dp)) {}
                    }
                }
                onNodeWithText("Добавить в плейлист · 1").assertIsDisplayed()
                onNodeWithText("? Second").performScrollTo().performClick()
                onNodeWithText("Добавить в плейлист · 2").performScrollTo().assertIsDisplayed()
                onNodeWithText("Снять выделение").performClick()
                onNodeWithText("Добавить в плейлист · 0").assertIsNotEnabled()
                check(library.saveImport(null, "Local", songs) == 2u)
                val id = library.collection().playlists.single().id
                check(library.saveImport(id, "", songs) == 0u && library.playlist().tracks == songs)
            }
            MusicLibrary.open(dir.path).use { check(it.collection().playlists.single().songs == songs) }
        } finally { dir.deleteRecursively() }
    }
}
