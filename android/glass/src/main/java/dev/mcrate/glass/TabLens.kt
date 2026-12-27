package dev.mcrate.glass

import android.graphics.RuntimeShader
import androidx.annotation.RequiresApi
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.drawscope.translate
import androidx.compose.ui.graphics.layer.drawLayer
import androidx.compose.ui.graphics.rememberGraphicsLayer
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp

/// Обрабатываем всю строку одним проходом, чтобы граница линзы могла делить даже одну букву.
@RequiresApi(33)
@Composable
fun Modifier.tabLens(position: Float, count: Int, lift: Float, idle: Color, accent: Color, fill: Color): Modifier {
    val code = shaderCode("tab_lens.agsl")
    val shader = remember(code) { RuntimeShader(code) }
    val layer = rememberGraphicsLayer()
    return drawWithContent {
        val pad = 16.dp.roundToPx()
        val cell = size.width / count
        val height = size.height * (.5f + .17f * lift)
        val width = cell * (.5f + .08f * lift)
        shader.setFloatUniform("density", density)
        shader.setFloatUniform("center", pad + cell * (.5f + position), pad + size.height / 2)
        shader.setFloatUniform("halfSize", width, height)
        shader.setFloatUniform("lift", lift)
        shader.setFloatUniform("idle", idle.red, idle.green, idle.blue, idle.alpha)
        shader.setFloatUniform("accent", accent.red, accent.green, accent.blue, accent.alpha)
        shader.setFloatUniform("fill", fill.red, fill.green, fill.blue, fill.alpha)
        layer.renderEffect = shader.effect("tabs")
        layer.record(IntSize(size.width.toInt() + pad * 2, size.height.toInt() + pad * 2)) {
            translate(pad.toFloat(), pad.toFloat()) { this@drawWithContent.drawContent() }
        }
        translate(-pad.toFloat(), -pad.toFloat()) { drawLayer(layer) }
    }
}
