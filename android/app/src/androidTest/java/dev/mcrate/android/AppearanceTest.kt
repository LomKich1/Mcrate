package dev.mcrate.android

import android.os.Build
import androidx.activity.compose.setContent
import androidx.media3.common.MediaItem
import androidx.media3.exoplayer.ExoPlayer
import androidx.test.platform.app.InstrumentationRegistry
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.*
import androidx.compose.ui.test.junit4.v2.createAndroidComposeRule
import androidx.test.ext.junit.runners.AndroidJUnit4
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

@RunWith(AndroidJUnit4::class)
class AppearanceTest {
    @get:Rule val compose = createAndroidComposeRule<MainActivity>()

    private fun design() = with(compose) {
        val visible = SemanticsMatcher("Видимая страница") { !it.boundsInRoot.isEmpty }
        onNode(hasContentDescription("Настройки") and visible).performClick()
        onNodeWithText("Оформление").performClick()
    }

    private fun back() = compose.onNodeWithContentDescription("Назад").performClick()

    @Test fun desktopThemesAndCustomColor() = with(compose) {
        check(activity.packageName == "dev.mcrate.android.smoke")
        val prefs = activity.preferences()
        val original = prefs.appearance()
        fun select(name: String) {
            onNodeWithContentDescription("Выбрать тему").performScrollTo().performClick()
            onNode(hasText(name) and hasAnyAncestor(isPopup())).performScrollTo().assertIsDisplayed().performClick()
            waitForIdle()
            check(prefs.appearance().palette.title == name)
        }
        try {
            design()
            select("Эмбермайр")
            check(prefs.appearance().desktopScheme().primary == androidx.compose.ui.graphics.Color(0xFFE9312F))
            select("Свой цвет")
            onNodeWithText("Светлая").performScrollTo().performClick()
            onNodeWithContentDescription("Цвет #58C579").performScrollTo().performClick()
            waitForIdle()
            check(prefs.appearance().light && prefs.appearance().accent == 0x58C579)
            select("Голубая")
            select("Тёмная")
        } finally { prefs.save(original) }
    }

    @Test fun sheetFollowsMiniPlayer() = with(compose) {
        check(activity.packageName == "dev.mcrate.android.smoke")
        val player = runOnUiThread {
            ExoPlayer.Builder(activity).build().apply { setMediaItem(MediaItem.fromUri("content://fixture/slide")) }
        }
        try {
            runOnUiThread { activity.setContent { LibraryScreen(player, false) {} } }
            val mini = onNodeWithTag("miniPlayer")
            val start = mini.fetchSemanticsNode().boundsInRoot.top
            mini.performTouchInput {
                down(center)
                repeat(8) { moveBy(androidx.compose.ui.geometry.Offset(0f, -start / 32f), 30) }
            }
            waitForIdle()
            val top = mini.fetchSemanticsNode().boundsInRoot.top
            val sheet = onNodeWithTag("fullPlayer").fetchSemanticsNode().boundsInRoot.top
            check(top in start * .70f..start * .87f && kotlin.math.abs(top - sheet) < 3f) { "$start → $top / $sheet" }
            mini.performTouchInput { up() }
            onNodeWithTag("fullPlayer").assertIsDisplayed()
        } finally { runOnUiThread { activity.setContent {}; player.release() } }
        Unit
    }

    /// Не запускаем воспроизведение и не меняем сохранённую очередь пользователя.
    @Test
    fun playerTakesSystemBackBeforeNestedPage() = with(compose) {
        check(activity.packageName == "dev.mcrate.android.smoke")
        val player = runOnUiThread {
            ExoPlayer.Builder(activity).build().apply { setMediaItem(MediaItem.fromUri("content://fixture/back")) }
        }
        fun systemBack() {
            InstrumentationRegistry.getInstrumentation().sendKeyDownUpSync(android.view.KeyEvent.KEYCODE_BACK)
            waitForIdle()
        }
        fun verify(title: String) {
            onNodeWithTag("miniPlayer").performClick()
            onNodeWithTag("fullPlayer").assertIsDisplayed()
            systemBack()
            waitUntil(3000) { onAllNodesWithTag("fullPlayer").fetchSemanticsNodes().isEmpty() }
            onNodeWithTag("fullPlayer").assertDoesNotExist()
            onNodeWithText(title).assertIsDisplayed()
            onNodeWithContentDescription("Назад").assertIsDisplayed()
            systemBack()
            onNodeWithContentDescription("Назад").assertDoesNotExist()
        }
        try {
            runOnUiThread { activity.setContent { LibraryScreen(player, false) {} } }
            onNodeWithTag("homeFeed").performScrollToKey("drops")
            val mini = onNodeWithTag("miniPlayer")
            val before = mini.fetchSemanticsNode()
            val y = before.boundsInRoot.top
            mainClock.autoAdvance = false
            try {
                onNodeWithText("Дневной дроп").performClick()
                mainClock.advanceTimeBy(96)
                val mid = mini.assertIsDisplayed().fetchSemanticsNode()
                check(mid.id == before.id)
                val top = mid.boundsInRoot.top
                mainClock.advanceTimeBy(400)
                val after = mini.assertIsDisplayed().fetchSemanticsNode()
                check(after.id == before.id && y < top && top < after.boundsInRoot.top) {
                    "Положение мини-плеера: $y → $top → ${after.boundsInRoot.top}"
                }
            } finally { mainClock.autoAdvance = true }
            verify("Дневной дроп")
            onNodeWithContentDescription("Коллекция").performClick()
            onNodeWithText("Альбомы").assertDoesNotExist()
            onNodeWithText("Очередь").assertDoesNotExist()
            onNodeWithText("Любимые").performClick()
            onNodeWithContentDescription("Обновить SoundCloud").assertDoesNotExist()
            verify("Любимые")
            onNodeWithText("Медиатека").assertIsDisplayed()
        } finally { runOnUiThread { activity.setContent {}; player.release() } }
        Unit
    }

    @Test
    fun searchSettingsAllowOneOrBothServices() = with(compose) {
        check(activity.packageName == "dev.mcrate.android.smoke")
        val search = (activity.application as McrateApplication).searchCoordinator
        val original = search.sources.value
        try {
            runOnIdle { (search.services - original.toSet()).forEach(search::toggle) }
            onNode(hasContentDescription("Настройки") and SemanticsMatcher("Видимая страница") { !it.boundsInRoot.isEmpty }).performClick()
            val youtube = onNode(hasText("YouTube Music") and isToggleable())
            val soundcloud = onNode(hasText("SoundCloud") and isToggleable())
            youtube.performScrollTo().assertIsOn().performClick()
            runOnIdle {
                check(search.sources.value == listOf("soundcloud"))
                search.toggle("soundcloud")
                check(search.sources.value == listOf("soundcloud"))
            }
            youtube.assertIsOff().performClick()
            soundcloud.assertIsOn().performClick()
            runOnIdle { check(search.sources.value == listOf("youtube")) }
            soundcloud.assertIsOff().performClick()
            runOnIdle { check(search.sources.value == search.services) }
        } finally {
            runOnIdle {
                (original - search.sources.value.toSet()).forEach(search::toggle)
                (search.sources.value - original.toSet()).forEach(search::toggle)
            }
        }
    }

    @Test
    fun navigationAndBothThemes() = with(compose) {
        check(activity.packageName == "dev.mcrate.android.smoke")
        val header = onNodeWithText("Mcrate").assertIsDisplayed().fetchSemanticsNode().boundsInRoot
        val home = onNodeWithTag("homeFeed")
        onNodeWithText("БЫСТРЫЙ ВЫБОР").assertDoesNotExist()
        onNodeWithText("По жанрам").assertDoesNotExist()
        home.performScrollToKey("drops")
        check(onNodeWithText("Mcrate").fetchSemanticsNode().boundsInRoot == header)
        onNodeWithText("Дневной дроп").performClick()
        onNodeWithContentDescription("Назад").assertIsDisplayed()
        onRoot().performTouchInput { swipeRight() }
        onNodeWithContentDescription("Главная").assertIsSelected()
        design()
        onNode(hasText("Liquid Glass") and hasClickAction()).performClick()
        if (Build.VERSION.SDK_INT >= 33) {
            onNodeWithText("Параметры стекла").performClick()
            onNodeWithText("Быстро").performClick()
            if (!activity.preferences().appearance().quiet) onNodeWithText("Уменьшить прозрачность").performClick()
            waitForIdle()
            val saved = activity.preferences().appearance()
            check(saved.quiet && saved.quality == dev.mcrate.glass.LiveBackdropQuality.Performance)
            onNodeWithText("Уменьшить прозрачность").performClick()
            onNodeWithText("Баланс").performClick()
            back()
        }
        back(); back()
        onNodeWithContentDescription("Поиск").performClick()
        onNodeWithText("Трек или исполнитель").assertIsDisplayed()
        onNodeWithText("YouTube Music").assertDoesNotExist()
        onRoot().performTouchInput { swipe(percentOffset(.5f, .65f), percentOffset(.5f, .3f)) }
        onNodeWithText("Трек или исполнитель").assertIsDisplayed()
        // Поле закреплено, список прокручивается под ним.
        val results = onNode(hasScrollToIndexAction() and SemanticsMatcher.keyIsDefined(SemanticsProperties.VerticalScrollAxisRange))
        check(results.fetchSemanticsNode().boundsInRoot.top >= onNodeWithText("Трек или исполнитель").fetchSemanticsNode().boundsInRoot.bottom)
        // Сначала возвращаем сетку жанров к началу, затем вытягиваем поле.
        results.performScrollToIndex(0)
        onRoot().performTouchInput { swipe(percentOffset(.5f, .3f), percentOffset(.5f, .65f)) }
        onNodeWithText("Трек или исполнитель").assertIsDisplayed()
        onNodeWithTag("navbar").performTouchInput { swipe(center, centerRight - androidx.compose.ui.geometry.Offset(10f, 0f)) }
        onNodeWithText("Любимые").performClick()
        onNodeWithContentDescription("Назад").assertIsDisplayed()
        onRoot().performTouchInput { swipeRight() }
        onNodeWithText("Медиатека").assertIsDisplayed()
        onNodeWithText("Недавно слушали").performClick()
        back()
        // В центре страницы может оказаться горизонтальная полка; листаем за пределами неё.
        onRoot().performTouchInput { swipe(percentOffset(.1f, .23f), percentOffset(.9f, .23f)) }
        onNodeWithText("Трек или исполнитель").assertIsDisplayed()
        design()
        onNodeWithText("Material 3 Expressive").performClick()
        back(); back()
        onNodeWithContentDescription("Главная").performClick()
        onNodeWithText("Mcrate").assertIsDisplayed()
        Unit
    }
}
