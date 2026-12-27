package dev.mcrate.android

import android.os.Build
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

    @Test
    fun navigationAndBothThemes() = with(compose) {
        check(activity.packageName == "dev.mcrate.android.smoke")
        val header = onNodeWithText("Mcrate").assertIsDisplayed().fetchSemanticsNode().boundsInRoot
        val home = onNodeWithTag("homeFeed")
        home.performScrollToNode(hasText("House"))
        check(onNodeWithText("Mcrate").fetchSemanticsNode().boundsInRoot == header)
        home.performScrollToKey("drops")
        onNodeWithText("Дневной дроп").performClick()
        onNodeWithText("По тому, что вы слушали сегодня").assertIsDisplayed()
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
        onNodeWithText("Трек или исполнитель").assertIsNotDisplayed()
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
