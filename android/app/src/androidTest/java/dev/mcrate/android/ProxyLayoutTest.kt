package dev.mcrate.android

import androidx.activity.compose.setContent
import androidx.compose.foundation.layout.Column
import androidx.compose.ui.test.*
import androidx.compose.ui.test.junit4.v2.createAndroidComposeRule
import org.junit.Rule
import org.junit.Test

class ProxyLayoutTest {
    @get:Rule val compose = createAndroidComposeRule<MainActivity>()

    @Test fun controlsAndConsent() = with(compose) {
        check(activity.packageName == "dev.mcrate.android.smoke")
        runOnUiThread { activity.setContent { Column { ProxyOptions() } } }
        onNodeWithText("Использовать прокси").assertIsOff()
        onNodeWithText("Никогда").performClick()
        onNodeWithText("Через час").performClick()
        onNodeWithText("Через час").assertIsDisplayed().performClick()
        onNodeWithText("Никогда").performClick()
        onNodeWithText("Обновить").performClick()
        onNodeWithText("Выбрать лучший прокси").assertIsDisplayed()
        onNodeWithText("Отмена").performClick()
        onNodeWithText("Добавить прокси").performClick()
        onNodeWithText("Свой прокси").assertIsDisplayed()
        Unit
    }
}
