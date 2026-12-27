package dev.mcrate.android

import androidx.compose.ui.test.*
import androidx.compose.ui.test.junit4.v2.createAndroidComposeRule
import androidx.test.ext.junit.runners.AndroidJUnit4
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

@RunWith(AndroidJUnit4::class)
class AppearanceTest {
    @get:Rule val compose = createAndroidComposeRule<MainActivity>()

    @Test
    fun navigationAndBothThemes() {
        check(compose.activity.packageName == "dev.mcrate.android.smoke")
        with(compose) {
            onNodeWithText("Mcrate").assertIsDisplayed()
            onNodeWithContentDescription("Оформление").performClick()
            onNodeWithText("Liquid Glass").performClick()
            onNodeWithContentDescription("Поиск").performClick()
            onNodeWithText("Трек или исполнитель").assertIsDisplayed()
            onNodeWithText("YouTube Music").performClick()
            onNodeWithContentDescription("Коллекция").performClick()
            onNodeWithText("Любимые").performClick()
            onNodeWithText("История").performClick()
            onNodeWithContentDescription("Оформление").performClick()
            onNodeWithText("Material 3 Expressive").performClick()
            onNodeWithContentDescription("Главная").performClick()
            onNodeWithText("Mcrate").assertIsDisplayed()
        }
    }
}
