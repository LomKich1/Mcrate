package dev.mcrate.android

import android.os.Build
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawWithCache
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import dev.mcrate.glass.Glass
import dev.mcrate.glass.GlassEdge
import dev.mcrate.glass.GlassStyle
import dev.mcrate.glass.LiveBackdrop

/// Настройки по умолчанию GraphicsSettings и коэффициенты из theme/glass.rs.
private val Appearance.glassBlur get() = (this[Optic.Blur] * .8f).dp
private val pageBlur = 24.dp
internal val playerRadius = 38.dp
internal val playerCoverRadius = 14.dp

@Composable
internal fun glassMaterial(radius: Dp): GlassStyle {
    val a = LocalAppearance.current
    val dark = a.palette != Palette.Light
    val tint = MaterialTheme.colorScheme.surfaceContainerHigh
    val alpha = (a[Optic.Opacity] * 255).toInt().coerceAtLeast(if (a.quiet) 236 else 0)
    return GlassStyle(
        radius = radius, blur = a.glassBlur, refraction = if (a.quiet) 0.dp else (a[Optic.Bend] * 4.4f).dp,
        edgeWidth = 22.dp, chromatic = if (a.quiet) 0f else a[Optic.Chroma], tint = tint.copy(alpha / 255f),
        brightness = if (dark) 1.10f else 1.04f, saturation = a[Optic.Saturation], edgeClarity = .8f,
        edgeLight = a[Optic.Edge] * (if (dark) 1.15f else .9f) * (if (a.quiet) .3f else 1f),
        adaptiveContrast = a[Optic.Contrast] * (if (dark) -1f else 1f),
        pointerLight = if (a.quiet || !a.animations) 0f else a[Optic.Pointer],
        shadow = a[Optic.Shadow] * (if (dark) .40f else .16f), shadowRadius = 36.dp, shadowOffset = 12.dp,
    )
}

@Composable
internal fun liveGlass() = LocalGlass.current && Build.VERSION.SDK_INT >= 33 && LocalView.current.isHardwareAccelerated

/// Только нижняя страница и обои попадают в закадровый проход.
@Composable
internal fun Backdrop(content: @Composable () -> Unit, overlay: @Composable BoxScope.() -> Unit) {
    val page: @Composable () -> Unit = {
        Box(Modifier.fillMaxSize().background(MaterialTheme.colorScheme.surface)) {
            val a = LocalAppearance.current
            if (a.photo != null) PhotoBackground(a)
            content()
        }
    }
    if (Build.VERSION.SDK_INT >= 33 && liveGlass()) {
        val a = LocalAppearance.current
        LiveBackdrop(maxOf(a.glassBlur, pageBlur), a.quality, content = page, overlay = overlay)
    } else Box(Modifier.fillMaxSize()) { page(); overlay() }
}

/// Как в library.rs и top_fade.rs на ПК: последние 6 dp шапки и ещё 14 dp под ней.
private val HeaderFade = 20.dp
private val HeaderDrop = 14.dp
private const val FadeSteps = 12

@Composable
internal fun BoxScope.PageEdge(height: Dp) {
    val area = Modifier.align(androidx.compose.ui.Alignment.TopCenter).fillMaxWidth().height(height + HeaderDrop)
    if (Build.VERSION.SDK_INT >= 33 && liveGlass()) {
        Glass(area, GlassStyle(blur = pageBlur, edgeFade = HeaderFade), edge = GlassEdge.Top)
    } else {
        val surface = MaterialTheme.colorScheme.surface
        Spacer(area.drawWithCache {
            val stops = Array(FadeSteps + 1) { i ->
                val t = i.toFloat() / FadeSteps
                t to surface.copy(alpha = 1f - t * t * (3f - 2f * t))
            }
            val mask = Brush.verticalGradient(*stops, startY = size.height - HeaderFade.toPx(), endY = size.height)
            onDrawBehind { drawRect(mask) }
        })
    }
}

@Composable
internal fun FloatingSurface(modifier: Modifier, shape: Shape, clipContent: Boolean = true, content: @Composable () -> Unit) {
    if (!LocalGlass.current) {
        Box(modifier.shadow(Metrics.inset, shape).clip(shape).background(MaterialTheme.colorScheme.surfaceContainerHigh)) { content() }
        return
    }
    val capsule = RoundedCornerShape(playerRadius)
    if (Build.VERSION.SDK_INT >= 33 && liveGlass()) {
        // Не обрезаем саму линзу: вне контура шейдер рисует тень.
        Box(modifier) {
            Glass(Modifier.matchParentSize(), glassMaterial(playerRadius))
            Box(if (clipContent) Modifier.clip(capsule) else Modifier) { content() }
        }
    } else {
        Box(modifier.clip(capsule).background(MaterialTheme.colorScheme.surfaceContainerHigh.copy(.94f))) { content() }
    }
}
