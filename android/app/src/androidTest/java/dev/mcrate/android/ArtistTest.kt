package dev.mcrate.android

import androidx.activity.compose.setContent
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.pager.rememberPagerState
import androidx.compose.runtime.*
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
import uniffi.mcrate_ffi.ArtistRelease

@RunWith(AndroidJUnit4::class)
class ArtistTest {
    @get:Rule val compose = createAndroidComposeRule<MainActivity>()
    private val songs = List(6) { Song("local:content://artist-test/$it", "Песня $it", "Тестовый автор", null, 5000, "Релиз $it") }

    @Test
    fun previewsOpenFullListsAndPreserveScroll() = with(compose) {
        check(activity.packageName == "dev.mcrate.android.smoke")
        val app = activity.application as McrateApplication
        val music = Music(app, LibraryState(), Playback(), null, emptySet())
        val albums = songs.map { ArtistRelease(null, it.album!!, null, false, 1u, listOf(it.info())) }
        val top = songs.map { it.copy(title = "Топ ${it.title}") }
        val glass = mutableStateOf(false)
        runOnUiThread {
            activity.setContent {
                CompositionLocalProvider(LocalGlass provides glass.value) {
                    BrowseStack(music, {}, {}, rememberPagerState { 3 }, 100.dp, true, remember { BrowseNavigator() }, dock = {}) { actions, padding ->
                        LazyColumn(Modifier.fillMaxSize().testTag("preview"), contentPadding = padding) {
                            artistSections(music, ArtistSection(top), ArtistSection(albums), ArtistSection(songs), actions.open)
                        }
                    }
                }
            }
        }
        for (mode in listOf(false, true)) {
            runOnIdle { glass.value = mode }
            val sections = listOf("Популярные треки" to "Топ Песня", "Альбомы" to "Релиз", "Все треки" to "Песня")
            for ((title, name) in sections) {
                val button = onNodeWithTag("all:$title")
                onNodeWithTag("preview").performScrollToNode(hasTestTag("all:$title"))
                onNodeWithTag("preview").performScrollToNode(hasText("$name 2"))
                onNodeWithText("$name 3").assertDoesNotExist()
                button.performScrollTo()
                val position = button.fetchSemanticsNode().boundsInRoot.top
                button.performClick()
                onNode(hasScrollToIndexAction()).performScrollToNode(hasText("$name 5"))
                onNodeWithText("$name 5").assertIsDisplayed()
                if (name == "Релиз") {
                    onNodeWithText("Релиз 5").performClick()
                    onNodeWithText("Песня 5").assertIsDisplayed()
                    onNodeWithContentDescription("Назад").performClick()
                }
                onNodeWithContentDescription("Назад").performClick()
                check(kotlin.math.abs(button.fetchSemanticsNode().boundsInRoot.top - position) < 2f)
            }
        }
    }

    @Test
    fun artistTapOpensAboveNestedPage() = with(compose) {
        check(activity.packageName == "dev.mcrate.android.smoke")
        val player = runOnUiThread { ExoPlayer.Builder(activity).build() }
        val app = activity.application as McrateApplication
        val music = Music(app, LibraryState(likes = songs), Playback(), songs.first(), emptySet())
        val visible = mutableStateOf(false)
        try {
            runOnUiThread {
                activity.setContent {
                    val navigator = remember { BrowseNavigator() }
                    Box {
                        BrowseStack(music, {}, {}, rememberPagerState { 3 }, 100.dp, !visible.value, navigator, dock = {}) { actions, padding ->
                            CollectionPage(music, androidx.compose.foundation.lazy.rememberLazyListState(), padding, actions)
                        }
                        if (visible.value) PlayerOverlay(rememberPlayerMotion(true) {}, music, player, navigator::artist) { visible.value = false }
                    }
                }
            }
            onNodeWithText("Исполнители").assertDoesNotExist()
            onNodeWithText("Любимые").performClick()
            onNodeWithText("Песня 1").assertIsDisplayed()
            runOnIdle { visible.value = true }
            onNodeWithTag("playerArtist").performClick()
            onNodeWithTag("fullPlayer").assertDoesNotExist()
            waitUntil(5000) { onAllNodesWithTag("artistPage").fetchSemanticsNodes().isNotEmpty() }
            onNodeWithText("Популярные треки").assertIsDisplayed()
            onNodeWithText("Релиз 0").assertIsDisplayed()
            onNodeWithText("Все треки").assertIsDisplayed()
            onNodeWithContentDescription("Назад").performClick()
            onNodeWithText("Песня 1").assertIsDisplayed()
        } finally { runOnUiThread { activity.setContent {}; player.release() } }
        Unit
    }

    @Test
    fun activePlaybackModesHaveThickerIcons() = with(compose) {
        check(activity.packageName == "dev.mcrate.android.smoke")
        val player = runOnUiThread { ExoPlayer.Builder(activity).build() }
        val app = activity.application as McrateApplication
        try {
            runOnUiThread {
                activity.setContent {
                    val music = Music(app, LibraryState(), rememberPlayback(player), songs.first(), emptySet())
                    PlayerOverlay(rememberPlayerMotion(true) {}, music, player) {}
                }
            }
            fun ink(label: String): Int {
                val pixels = onNodeWithContentDescription(label).captureToImage().toPixelMap()
                val background = pixels[0, 0]
                return (0 until pixels.width).sumOf { x ->
                    (0 until pixels.height).count { y -> pixels[x, y] != background }
                }
            }
            val shuffle = ink("Перемешать")
            onNodeWithContentDescription("Перемешать").performClick()
            check(ink("Отключить перемешивание") > shuffle * 1.15)
            val repeat = ink("Повтор выключен")
            onNodeWithContentDescription("Повтор выключен").performClick()
            check(ink("Повтор очереди") > repeat * 1.15)
            onNodeWithContentDescription("Повтор очереди").performClick()
            check(ink("Повтор трека") > repeat * 1.15)
            onNodeWithContentDescription("Повтор трека").performClick()
            check(ink("Повтор выключен") == repeat)
        } finally { runOnUiThread { activity.setContent {}; player.release() } }
        Unit
    }

    @Test
    fun artworkSwipesAndButtonsNavigateTheSameQueue() = with(compose) {
        check(activity.packageName == "dev.mcrate.android.smoke")
        val app = activity.application as McrateApplication
        val player = runOnUiThread { ExoPlayer.Builder(activity).build() }
        try {
            runOnUiThread {
                player.setMediaItems(songs.take(2).map { song ->
                    androidx.media3.common.MediaItem.Builder().setMediaId(song.id).setUri(song.id.removePrefix("local:")).build()
                })
                activity.setContent {
                    val playback = rememberPlayback(player)
                    val music = Music(app, LibraryState(), playback, songs[playback.index], emptySet())
                    PlayerOverlay(rememberPlayerMotion(true) {}, music, player) {}
                }
            }
            val cover = onNodeWithTag("playerArtwork")
            val start = cover.fetchSemanticsNode().boundsInRoot
            cover.performTouchInput {
                down(percentOffset(.8f, .5f))
                moveTo(percentOffset(.65f, .5f), 60)
                moveTo(percentOffset(.4f, .5f), 90)
            }
            val current = onNodeWithTag("coverPage:0").fetchSemanticsNode().boundsInRoot
            val incoming = onNodeWithTag("coverPage:1").fetchSemanticsNode().boundsInRoot
            check(current.right < start.right - start.width * .2f && incoming.left < start.right - start.width * .2f)
            runOnUiThread { check(player.currentMediaItemIndex == 0) }
            cover.performTouchInput { moveTo(percentOffset(.8f, .5f), 180); up() }
            onNodeWithText("Песня 0").assertIsDisplayed()
            cover.performTouchInput { swipeLeft() }
            onNodeWithText("Песня 1").assertIsDisplayed()
            cover.performTouchInput { swipeLeft() }
            onNodeWithText("Песня 1").assertIsDisplayed()
            cover.performTouchInput { swipeRight() }
            onNodeWithText("Песня 0").assertIsDisplayed()
            onNodeWithContentDescription("Следующий трек").performClick()
            onNodeWithText("Песня 1").assertIsDisplayed()
            onNodeWithContentDescription("Предыдущий трек").performClick()
            onNodeWithText("Песня 0").assertIsDisplayed()
            onNodeWithContentDescription("Меню трека Песня 0").performClick()
            onNodeWithText("Добавить в плейлист").assertIsDisplayed()
            onNodeWithText("Поделиться").assertIsDisplayed()
        } finally { runOnUiThread { activity.setContent {}; player.release() } }
        Unit
    }

    @Test
    fun lyricsAlsoFadeInAfterSlowResponse() = with(compose) {
        check(activity.packageName == "dev.mcrate.android.smoke")
        val loading = mutableStateOf(true)
        runOnUiThread {
            activity.setContent {
                LyricsReveal(loading.value, Modifier.size(200.dp).background(Color.Black).testTag("late")) {
                    Box(Modifier.fillMaxSize().background(Color.White))
                }
            }
        }
        fun brightness() = onNodeWithTag("late").captureToImage().toPixelMap().let { it[30, it.height / 2].red }
        check(brightness() < .05f)
        mainClock.autoAdvance = false
        try {
            runOnUiThread { loading.value = false }
            mainClock.advanceTimeBy(128)
            check(brightness() in .05f.. .95f)
            check(onNodeWithTag("late").captureToImage().toPixelMap()[30, 3].red < .05f)
            mainClock.advanceTimeBy(320)
            check(brightness() > .95f)
        } finally { mainClock.autoAdvance = true }
    }

    @Test
    fun artworkMovesUpAndFadesWhileTextAppears() = with(compose) {
        check(activity.packageName == "dev.mcrate.android.smoke")
        val show = mutableStateOf(false)
        val reduce = mutableStateOf(false)
        runOnUiThread {
            activity.setContent {
                CompositionLocalProvider(LocalReduceMotion provides reduce.value) {
                    ArtworkTransition(show.value, Modifier.size(200.dp).background(Color.Black).testTag("frame"),
                        { Box(Modifier.fillMaxSize().background(Color.Red)) }, { Box(Modifier.fillMaxSize().background(Color.Blue)) })
                }
            }
        }
        fun frame() = onNodeWithTag("frame").captureToImage().toPixelMap()
        check(frame()[30, 30].red > .95f)
        mainClock.autoAdvance = false
        try {
            runOnUiThread { show.value = true }
            mainClock.advanceTimeBy(176)
            val middle = frame()
            val x = middle.width / 2
            val red = (0 until middle.height).filter { middle[x, it].red > .02f }
            val blue = (0 until middle.height).filter { middle[x, it].blue > .02f }
            check(red.isNotEmpty() && blue.isNotEmpty() && red.last() < blue.first())
            check(middle[x, 5].red < .95f && middle[5, 5].red < .02f)
            mainClock.advanceTimeBy(500)
            onNodeWithTag("playerArtwork").assertDoesNotExist()
            check(frame()[30, 30].blue > .95f)
            runOnUiThread { show.value = false }
            mainClock.advanceTimeBy(176)
            check(frame()[x, 5].red in .02f.. .99f)
            mainClock.advanceTimeBy(500)
            onNodeWithTag("playerLyrics").assertDoesNotExist()
            runOnUiThread { reduce.value = true; show.value = true }
            mainClock.advanceTimeBy(64)
            check(frame()[30, 30].blue > .95f)
        } finally { mainClock.autoAdvance = true }
    }
}
