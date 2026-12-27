package dev.mcrate.android

import android.graphics.RenderEffect
import android.graphics.RuntimeShader
import android.graphics.Shader
import android.os.Build
import androidx.annotation.RequiresApi
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.*
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.*
import androidx.compose.ui.graphics.drawscope.translate
import androidx.compose.ui.graphics.layer.GraphicsLayer
import androidx.compose.ui.graphics.layer.drawLayer
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.layout.positionInRoot
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.unit.dp

/// Записываем только нижний слой, иначе стекло попало бы в собственное отражение.
@Composable
internal fun Backdrop(content: @Composable () -> Unit, overlay: @Composable BoxScope.() -> Unit) {
    val layer = if (LocalGlass.current && Build.VERSION.SDK_INT >= 31) rememberGraphicsLayer() else null
    Box(Modifier.fillMaxSize()) {
        val capture = if (layer == null) Modifier else Modifier.drawWithContent {
            layer.record { this@drawWithContent.drawContent() }
            drawLayer(layer)
        }
        Box(Modifier.fillMaxSize().then(capture).background(MaterialTheme.colorScheme.surface)) {
            if (LocalGlass.current) Aurora()
            content()
        }
        CompositionLocalProvider(LocalBackdrop provides layer) { overlay() }
    }
}

private val LocalBackdrop = staticCompositionLocalOf<GraphicsLayer?> { null }

@Composable
private fun Aurora() {
    val colors = MaterialTheme.colorScheme
    Spacer(Modifier.fillMaxSize().drawWithContent {
        val radius = size.minDimension
        val mint = Offset(size.width, size.height * .15f)
        val violet = Offset(0f, size.height * .9f)
        drawRect(Brush.radialGradient(listOf(colors.primary.copy(.22f), Color.Transparent), mint, radius))
        drawRect(Brush.radialGradient(listOf(colors.tertiary.copy(.28f), Color.Transparent), violet, radius))
    })
}

/// На API 26–30 усиливаем тонировку, чтобы текст не сливался со строками сзади.
@Composable
internal fun FloatingSurface(modifier: Modifier, shape: Shape, content: @Composable () -> Unit) {
    val base = modifier.shadow(Metrics.inset, shape).clip(shape)
    if (LocalGlass.current) GlassSurface(base, shape, content)
    else MaterialSurface(base, content)
}

@Composable
private fun MaterialSurface(modifier: Modifier, content: @Composable () -> Unit) {
    Box(modifier.background(MaterialTheme.colorScheme.surfaceContainerHigh)) { content() }
}

@Composable
private fun GlassSurface(modifier: Modifier, shape: Shape, content: @Composable () -> Unit) {
    val backdrop = LocalBackdrop.current
    val fill = MaterialTheme.colorScheme.surfaceContainer
    val rim = Brush.linearGradient(listOf(Color.White.copy(.5f), Color.White.copy(.06f), Color.White.copy(.24f)))
    val film = Brush.verticalGradient(listOf(Color.White.copy(.12f), Color.Transparent, Color.White.copy(.04f)))
    Box(modifier.border(1.dp, rim, shape)) {
        if (backdrop != null && Build.VERSION.SDK_INT >= 31) Lens(backdrop)
        val tint = fill.copy(if (backdrop == null) .94f else .62f)
        Box(Modifier.background(tint).background(film)) { content() }
    }
}

/// Эффект применяется к копии участка под панелью, а не к тексту и кнопкам.
@RequiresApi(31)
@Composable
private fun BoxScope.Lens(backdrop: GraphicsLayer) {
    var origin by remember { mutableStateOf(Offset.Zero) }
    val radius = with(LocalDensity.current) { Metrics.gap.toPx() }
    val blur = remember(radius) { RenderEffect.createBlurEffect(radius, radius, Shader.TileMode.CLAMP) }
    val lens = if (Build.VERSION.SDK_INT >= 33) remember(blur) { Refraction(blur) } else null
    Spacer(Modifier.matchParentSize().onGloballyPositioned { origin = it.positionInRoot() }
        .graphicsLayer {
            renderEffect = if (Build.VERSION.SDK_INT >= 33 && lens != null) {
                lens.effect(size.width, size.height)
            } else blur.asComposeRenderEffect()
        }.drawWithContent { translate(-origin.x, -origin.y) { drawLayer(backdrop) } })
}

/// AGSL (шейдер Android) сжимает фон у скруглённой кромки; внутри остаётся чистый блюр.
@RequiresApi(33)
private class Refraction(private val blur: RenderEffect) {
    private val shader = RuntimeShader("""
        uniform shader background;
        uniform float2 bounds;
        half4 main(float2 p) {
            float2 halfSize = bounds * 0.5;
            float2 delta = p - halfSize;
            float2 edge = max(abs(delta) - halfSize + halfSize.y, 0.0);
            float dist = length(edge);
            float bend = smoothstep(0.55, 1.0, dist / max(halfSize.y, 1.0));
            float2 normal = sign(delta) * edge / max(dist, 1.0);
            return background.eval(p - normal * bend * halfSize.y * 0.28);
        }
    """.trimIndent())

    fun effect(width: Float, height: Float): androidx.compose.ui.graphics.RenderEffect {
        shader.setFloatUniform("bounds", width, height)
        val bend = RenderEffect.createRuntimeShaderEffect(shader, "background")
        return RenderEffect.createChainEffect(bend, blur).asComposeRenderEffect()
    }
}
