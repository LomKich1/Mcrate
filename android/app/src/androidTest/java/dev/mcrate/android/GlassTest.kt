package dev.mcrate.android

import androidx.activity.compose.setContent
import androidx.compose.foundation.layout.*
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.toPixelMap
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.test.*
import androidx.compose.ui.test.junit4.v2.createAndroidComposeRule
import androidx.compose.ui.unit.dp
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.filters.SdkSuppress
import dev.mcrate.glass.*
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

@RunWith(AndroidJUnit4::class)
@SdkSuppress(minSdkVersion = 33)
class GlassTest {
    @get:Rule val compose = createAndroidComposeRule<MainActivity>()

    /// На контрастной решётке фильтрация видна сверху, а внизу остаются исходные пиксели.
    @Test
    fun pageBlurOnlyAtTop() = with(compose) {
        check(activity.packageName == "dev.mcrate.android.smoke")
        runOnUiThread {
            activity.setContent {
                androidx.compose.runtime.CompositionLocalProvider(LocalGlass provides true) {
                    Box(Modifier.fillMaxSize().testTag("edge")) {
                        Backdrop(content = {
                            Spacer(Modifier.fillMaxSize().drawBehind {
                                drawRect(Color.Black)
                                for (x in 0 until size.width.toInt() step 4) {
                                    drawRect(Color.White, Offset(x.toFloat(), 0f), Size(2f, size.height))
                                }
                            })
                        }) { PageEdge(240.dp) }
                    }
                }
            }
        }
        val pixels = onNodeWithTag("edge").captureToImage().toPixelMap()
        fun contrast(y: Int): Float {
            val row = (100..160).map { pixels[it, y].red }
            return row.max() - row.min()
        }
        check(contrast(pixels.height / 12) < .15f)
        check(contrast(pixels.height * 11 / 12) > .90f)
    }

    /// Контроль между бывшими вершинами 24-угольника: допустим один пиксель сглаживания.
    @Test
    fun circleHasNoFlatSides() = with(compose) {
        check(activity.packageName == "dev.mcrate.android.smoke")
        runOnUiThread {
            activity.setContent {
                LiveBackdrop(0.dp, content = {
                    Spacer(Modifier.fillMaxSize().drawBehind { drawRect(Color.Black) })
                }) {
                    Glass(Modifier.align(Alignment.Center).size(200.dp).testTag("circle"),
                        GlassStyle(radius = 100.dp, blur = 0.dp, refraction = 0.dp, edgeLight = 0f,
                            tint = Color.White, shadow = 0f))
                }
            }
        }
        val image = onNodeWithTag("circle").captureToImage().toPixelMap()
        val radius = image.width / 2.0
        for (i in 0 until 24) {
            val angle = (i + .5) * Math.PI / 12
            for (offset in listOf(-1.1, 1.1)) {
                val x = (radius + (radius + offset) * kotlin.math.cos(angle)).toInt()
                val y = (radius + (radius + offset) * kotlin.math.sin(angle)).toInt()
                if (x in 0 until image.width && y in 0 until image.height) {
                    check((image[x, y].red > .5f) == (offset < 0)) { "Радиус не совпал в точке $x, $y" }
                }
            }
        }
    }

    /// Проверяем результат GPU через PixelCopy, а не просто наличие узла Compose.
    @Test
    fun backdropMovesBlurIsLinearAndTouchLightsTheRim() = with(compose) {
        check(activity.packageName == "dev.mcrate.android.smoke")
        val split = mutableFloatStateOf(.5f)
        val style = GlassStyle(blur = 18.dp, tint = Color.Transparent, saturation = 1f,
            brightness = 1f, edgeLight = 1f, pointerLight = 1f, shadow = 0f)
        runOnUiThread {
            activity.setContent {
                LiveBackdrop(style.blur, LiveBackdropQuality.Full, content = {
                    Spacer(Modifier.fillMaxSize().drawBehind {
                        drawRect(Color.Blue)
                        drawRect(Color.Red, size = Size(size.width * split.floatValue, size.height))
                        if (split.floatValue == 0f) {
                            drawRect(Color.Black)
                            for (x in 0 until size.width.toInt() step 2) {
                                drawRect(Color.White, Offset(x.toFloat(), 0f), Size(1f, size.height))
                            }
                        }
                    })
                }) {
                    Glass(Modifier.align(Alignment.Center).size(240.dp, 96.dp).testTag("lens"), style)
                }
            }
        }
        val lens = onNodeWithTag("lens")
        fun pixels() = lens.captureToImage().toPixelMap()
        val image = pixels()
        val x = image.width / 2
        val y = image.height / 2
        check(image[x / 2, y].red > .9f && image[x + x / 2, y].blue > .9f) { "Неверная привязка фона: ${image[x / 2, y]}, ${image[x+x/2, y]}" }
        check(image[x, y].red in .25f.. .85f && image[x, y].blue in .25f.. .85f) { "Нет размытия: ${image[x,y]}" }
        runOnIdle { split.floatValue = .95f }
        val moved = pixels()
        check(moved[x + x / 2, y].red > .9f) { "Фон застыл: ${moved[x+x/2,y]}" }
        lens.performTouchInput { down(Offset(center.x, 2f)) }
        val lit = pixels()
        lens.performTouchInput { up() }
        check(lit[x, 1].green > moved[x, 1].green + .04f) { "Блик не отреагировал: ${moved[x,1]} → ${lit[x,1]}" }
        runOnIdle { split.floatValue = 0f }
        val grey = pixels()[x, y]
        // sRGB(линейные 50 %) ≈ 0.735; гамма-усреднение дало бы 0.5.
        check(grey.red in .70f.. .77f && grey.blue in .70f.. .77f) { "Ошибка линейной фильтрации: $grey" }
    }
}
