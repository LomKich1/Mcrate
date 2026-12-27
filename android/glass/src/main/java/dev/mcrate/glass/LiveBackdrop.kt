package dev.mcrate.glass

import android.graphics.RenderEffect
import android.graphics.RuntimeShader
import androidx.annotation.RequiresApi
import androidx.compose.foundation.layout.*
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.asComposeRenderEffect
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.clipRect
import androidx.compose.ui.graphics.drawscope.scale
import androidx.compose.ui.graphics.drawscope.translate
import androidx.compose.ui.graphics.layer.GraphicsLayer
import androidx.compose.ui.graphics.layer.drawLayer
import androidx.compose.ui.graphics.rememberGraphicsLayer
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.PointerEventType
import androidx.compose.ui.input.pointer.PointerType
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.layout.positionInRoot
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.IntSize

/// Доля разрешения только закадровой страницы. Сам интерфейс всегда полноразмерный.
enum class LiveBackdropQuality(val scale: Float) { Full(1f), Balanced(.75f), Performance(.5f) }

internal class Backdrop(
    val screen: IntSize,
    val scale: Float,
    val levels: List<IntSize>,
    val atlas: GraphicsLayer,
) {
    var origin by mutableStateOf(Offset.Zero)
    var pointer by mutableStateOf<Offset?>(null)
}

internal val LocalBackdrop = staticCompositionLocalOf<Backdrop?> { null }

/// Один граф RenderNode на страницу, без снимков экрана и чтения пикселей на CPU.
/// Важно: overlay не входит в запись page, иначе шейдер читал бы собственный результат.
@RequiresApi(33)
@Composable
fun LiveBackdrop(
    maxBlur: Dp,
    quality: LiveBackdropQuality = LiveBackdropQuality.Balanced,
    content: @Composable () -> Unit,
    overlay: @Composable BoxScope.() -> Unit,
) {
    BoxWithConstraints(Modifier.fillMaxSize()) {
        val screen = IntSize(constraints.maxWidth, constraints.maxHeight)
        val blur = with(LocalDensity.current) { maxBlur.toPx() }
        val levels = remember(screen, quality, blur) { pyramidSizes(screen, quality.scale, blur) }
        val page = rememberGraphicsLayer()
        val atlas = rememberGraphicsLayer()
        val backdrop = remember(screen, quality, levels) { Backdrop(screen, quality.scale, levels, atlas) }
        val mips = rememberMips(levels)
        Box(Modifier.fillMaxSize().onGloballyPositioned { backdrop.origin = it.positionInRoot() }
            .pointerInput(backdrop) { awaitPointerEventScope {
                try {
                    while (true) {
                        val event = awaitPointerEvent(PointerEventPass.Initial)
                        val change = event.changes.firstOrNull { it.pressed || it.type == PointerType.Mouse }
                        backdrop.pointer = if (event.type == PointerEventType.Exit) null else change?.position
                    }
                } finally { backdrop.pointer = null }
            } }) {
            Box(Modifier.fillMaxSize().drawWithContent {
                page.record { this@drawWithContent.drawContent() }
                drawLayer(page)
                recordAtlas(page, backdrop, mips)
            }) { content() }
            CompositionLocalProvider(LocalBackdrop provides backdrop) { overlay() }
        }
    }
}

@Composable
internal fun shaderCode(name: String): String {
    val assets = LocalContext.current.assets
    return remember(assets, name) { assets.open(name).bufferedReader().use { it.readText() } }
}

@RequiresApi(33)
internal fun RuntimeShader.effect(input: String) = RenderEffect.createRuntimeShaderEffect(this, input).asComposeRenderEffect()

@RequiresApi(33)
@Composable
private fun rememberMips(levels: List<IntSize>): List<GraphicsLayer> {
    val code = shaderCode("mipgen.agsl")
    return levels.mapIndexed { index, output ->
        val layer = rememberGraphicsLayer()
        if (index != 0) {
            val input = levels[index - 1]
            layer.renderEffect = remember(code, input, output) {
                RuntimeShader(code).apply {
                    setFloatUniform("inputSize", input.width.toFloat(), input.height.toFloat())
                    setFloatUniform("outputSize", output.width.toFloat(), output.height.toFloat())
                }.effect("src")
            }
        }
        layer
    }
}

/// RenderEffect имеет один динамический вход. Укладываем mip-уровни рядом, без перекрытия.
/// Каждый фильтр получает полный предыдущий уровень и записывает результат в левый верхний угол.
private fun DrawScope.recordAtlas(page: GraphicsLayer, backdrop: Backdrop, mips: List<GraphicsLayer>) {
    val levels = backdrop.levels
    val base = levels.first()
    mips.first().record(base) {
        scale(backdrop.scale, backdrop.scale, Offset.Zero) { drawLayer(page) }
    }
    for (index in 1..levels.lastIndex) {
        mips[index].record(levels[index - 1]) { drawLayer(mips[index - 1]) }
    }
    val width = base.width + (levels.getOrNull(1)?.width ?: 0)
    backdrop.atlas.record(IntSize(width, base.height + 1)) {
        clipRect(0f, 0f, base.width.toFloat(), base.height.toFloat()) { drawLayer(mips.first()) }
        for (index in 1..levels.lastIndex) {
            translate(base.width.toFloat(), (base.height - levels[index - 1].height).toFloat()) {
                val output = levels[index]
                clipRect(0f, 0f, output.width.toFloat(), output.height.toFloat()) { drawLayer(mips[index]) }
            }
        }
    }
}
