package dev.mcrate.android

import androidx.activity.compose.setContent
import androidx.compose.foundation.layout.Column
import androidx.compose.ui.test.*
import androidx.compose.ui.test.junit4.v2.createAndroidComposeRule
import org.junit.Rule
import org.junit.Test

class ProxyLayoutTest {
    @get:Rule val compose = createAndroidComposeRule<MainActivity>()

    @Test fun bestSavedPerService() {
        val pool = listOf(RouteResult("", "", 1, 1), RouteResult("a", "", 35, null),
            RouteResult("b", "", 50, 15), RouteResult("c", "", null, 60))
        check(pool.bestProxy(true) == "a" && pool.bestProxy(false) == "b")
        check(pool.take(2).bestProxy(false) == null)
        check(pool.savedRoutes("b", "c") == NetworkState(RouteMode.Manual, "b", "c", pool))
        check(pool.savedRoutes("b", null) == NetworkState(RouteMode.Manual, "b", "b", pool))
        check(pool.savedRoutes("missing", "a") == NetworkState(RouteMode.Auto, "a", "b", pool))
        check(pool.take(1).savedRoutes(null, null) == null)
    }

    @Test fun recheckOnlySavedProxies() = kotlinx.coroutines.runBlocking {
        val direct = RouteResult("", "Напрямую", 3, 5)
        val rows = listOf(direct, RouteResult("a", "Свой", 50, null), RouteResult("b", "PL", null, 20))
        for (mode in RouteMode.entries) {
            val old = NetworkState(mode, if (mode == RouteMode.Off) null else "a", results = rows)
            val checked = mutableListOf<String>()
            val next = old.recheckSaved { row ->
                checked += row.address
                row.copy(sc = null, yt = if (row.address == "b") 10 else null)
            }
            check(checked.sorted() == listOf("a", "b"))
            check(next == old.copy(results = listOf(direct, rows[1].copy(sc = null), rows[2].copy(yt = 10))))
        }
    }

    @Test fun controlsAndConsent() = with(compose) {
        check(activity.packageName == "dev.mcrate.android.smoke")
        runOnUiThread { activity.setContent { Column { ProxyOptions() } } }
        onNodeWithText("Использовать прокси").assertIsOff().assertIsNotEnabled()
        onNodeWithText("Никогда").performClick()
        onNodeWithText("VPN").performClick()
        onNodeWithText("Мобильная сеть").performClick()
        onNodeWithText("Wi-Fi").assertIsDisplayed()
        onNodeWithText("ОК").performClick()
        onNodeWithText("Сетей: 2").performClick()
        onNodeWithText("VPN").performClick()
        onNodeWithText("Мобильная сеть").performClick()
        onNodeWithText("ОК").performClick()
        onNodeWithText("Обновить").assertIsDisplayed().assertIsNotEnabled()
        onNodeWithText("Добавить прокси").performClick()
        onNodeWithText("Автоподбор").performClick()
        onNodeWithText("Выбрать лучший прокси").assertIsDisplayed()
        onNodeWithText("Отмена").performClick()
        onNodeWithText("Добавить прокси").performClick()
        onNodeWithText("Прокси-сервер").assertIsDisplayed()
        onNodeWithText("HTTP CONNECT").performClick()
        onNodeWithText("Проверить").assertIsNotEnabled()
        Unit
    }
}
