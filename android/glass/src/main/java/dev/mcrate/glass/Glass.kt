package dev.mcrate.glass

import android.graphics.RuntimeShader
import androidx.annotation.RequiresApi
import androidx.compose.foundation.layout.Spacer
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.drawscope.clipRect
import androidx.compose.ui.graphics.drawscope.translate
import androidx.compose.ui.graphics.layer.drawLayer
import androidx.compose.ui.graphics.rememberGraphicsLayer
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.layout.positionInRoot
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import kotlin.math.abs
import kotlin.math.ceil

/// GlassStyle::regular(). Размеры в dp соответствуют логическим точкам egui.
@Immutable
data class GlassStyle(
    val radius: Dp = 22.dp, val smoothing: Float = .6f,
    val blur: Dp = 10.dp, val refraction: Dp = 14.dp, val edgeWidth: Dp = 8.dp,
    val chromatic: Float = .3f, val tint: Color = Color(0x34FFFFFF),
    val brightness: Float = 1.06f, val saturation: Float = 1.2f,
    val edgeLight: Float = .9f, val adaptiveContrast: Float = 0f, val pointerLight: Float = 0f,
    val edgeClarity: Float = .8f, val shadow: Float = .045f,
    val shadowRadius: Dp = 18.dp, val shadowOffset: Dp = 3.dp, val shadowSpread: Dp = 0.dp,
    /// Полоса ослабления краевого размытия. Ноль оставляет переход на всю высоту или ширину.
    val edgeFade: Dp = 0.dp,
)

/// Координаты дорожки в физических пикселях относительно линзы.
data class GlassTrack(val rect: Rect, val left: Color, val right: Color)

enum class GlassEdge(val direction: Float) { Top(1f), Bottom(-1f), Left(2f), Right(-2f) }

/// Текст и интерактивные элементы рисует вызывающий код поверх линзы, не внутри фильтра.
@RequiresApi(33)
@Composable
fun Glass(modifier: Modifier, style: GlassStyle, opacity: Float = 1f, track: GlassTrack? = null, edge: GlassEdge? = null) {
    val backdrop = checkNotNull(LocalBackdrop.current) { "Glass требует LiveBackdrop" }
    val layer = rememberGraphicsLayer()
    val code = shaderCode("glass.agsl")
    val shader = remember(code) { RuntimeShader(code) }
    var origin by remember { mutableStateOf(Offset.Zero) }
    Spacer(modifier.onGloballyPositioned { origin = it.positionInRoot() }.drawWithContent {
        if (size.isEmpty() || opacity <= 0f) return@drawWithContent
        val pad = if (style.shadow <= 0f || edge != null) 0f else
            ceil(style.shadowRadius.toPx() + abs(style.shadowOffset.toPx()) + style.shadowSpread.toPx().coerceAtLeast(0f))
        val extent = IntSize(ceil(size.width + pad * 2).toInt(), ceil(size.height + pad * 2).toInt())
        val base = backdrop.levels.first()
        val input = IntSize(maxOf(extent.width, base.width + base.width / 2), maxOf(extent.height, base.height + 1))
        val pos = origin - backdrop.origin
        shader.geometry(backdrop, pos, size, pad)
        shader.material(style, density, size, backdrop.pointer)
        shader.setFloatUniform("opacity", opacity.coerceIn(0f, 1f))
        shader.setFloatUniform("direction", edge?.direction ?: 0f)
        shader.setFloatUniform("edgeFade", style.edgeFade.toPx())
        shader.track(track, pos)
        layer.renderEffect = shader.effect("atlas")
        layer.record(input) { drawLayer(backdrop.atlas) }
        translate(-pad, -pad) {
            clipRect(0f, 0f, extent.width.toFloat(), extent.height.toFloat()) { drawLayer(layer) }
        }
    })
}

@RequiresApi(33)
private fun RuntimeShader.geometry(backdrop: Backdrop, pos: Offset, size: Size, pad: Float) {
    val base = backdrop.levels.first()
    setFloatUniform("screenSize", backdrop.screen.width.toFloat(), backdrop.screen.height.toFloat())
    setFloatUniform("baseSize", base.width.toFloat(), base.height.toFloat())
    setFloatUniform("maxLod", backdrop.levels.lastIndex.toFloat())
    setFloatUniform("scale", backdrop.scale)
    setFloatUniform("origin", pos.x, pos.y)
    setFloatUniform("bounds", size.width, size.height)
    setFloatUniform("padding", pad)
}

@RequiresApi(33)
private fun RuntimeShader.material(s: GlassStyle, density: Float, size: Size, pointer: Offset?) {
    setFloatUniform("density", density)
    setFloatUniform("corner", cornerPoints(s.radius.value * density, s.smoothing, size.minDimension * .5f))
    setFloatUniform("optics", s.blur.value * density, s.refraction.value * density, s.edgeWidth.value * density, s.edgeClarity)
    setFloatUniform("colorFx", s.chromatic, s.brightness, s.saturation, s.edgeLight)
    setFloatUniform("shadowFx", s.shadow, s.shadowRadius.value * density, s.shadowOffset.value * density, s.shadowSpread.value * density)
    setFloatUniform("interaction", pointer?.x ?: 0f, pointer?.y ?: 0f, if (pointer == null) 0f else s.pointerLight, s.adaptiveContrast)
    color("tint", s.tint)
}

@RequiresApi(33)
private fun RuntimeShader.color(name: String, color: Color) = setFloatUniform(name, color.red, color.green, color.blue, color.alpha)

@RequiresApi(33)
private fun RuntimeShader.track(track: GlassTrack?, pos: Offset) {
    val rect = track?.rect?.translate(pos) ?: Rect.Zero
    setFloatUniform("track", rect.left, rect.top, rect.right, rect.bottom)
    color("trackLeft", track?.left ?: Color.Transparent)
    color("trackRight", track?.right ?: Color.Transparent)
}
