package dev.mcrate.android

import android.graphics.Bitmap
import android.os.Build
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.graphics.*
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import dev.mcrate.glass.Glass
import dev.mcrate.glass.GlassEdge
import dev.mcrate.glass.GlassStyle
import dev.mcrate.glass.LiveBackdrop
import kotlin.math.sqrt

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
            if (a.photo != null) PhotoBackground(a) else if (a.glass) Wallpaper()
            content()
        }
    }
    if (Build.VERSION.SDK_INT >= 33 && liveGlass()) {
        val a = LocalAppearance.current
        LiveBackdrop(maxOf(a.glassBlur, pageBlur), a.quality, content = page, overlay = overlay)
    } else Box(Modifier.fillMaxSize()) { page(); overlay() }
}

/// Градиент размытия страницы под плавающими элементами, без дополнительной плёнки.
@Composable
internal fun BoxScope.PageEdge(height: Dp) {
    if (Build.VERSION.SDK_INT >= 33 && liveGlass()) {
        Glass(Modifier.align(androidx.compose.ui.Alignment.BottomCenter).fillMaxWidth().height(height),
            GlassStyle(blur = pageBlur), edge = GlassEdge.Bottom)
    }
}

/// Обои ПК: смешивание в гамме sRGB, затем центральная обрезка с сохранением пропорций.
private data class Blob(val x: Float, val y: Float, val radius: Float, val color: Color, val strength: Float)

@Composable
private fun Wallpaper() {
    val p = MaterialTheme.colorScheme
    val bitmap = remember(p) {
        val blobs = listOf(
            Blob(.18f, .28f, .55f, p.primary, .38f), Blob(.82f, .22f, .50f, p.tertiaryContainer, .42f),
            Blob(.55f, .88f, .60f, p.secondaryContainer, .36f), Blob(.92f, .80f, .35f, p.primaryContainer, .30f),
        )
        val w = 512
        val h = 320
        val pixels = IntArray(w * h) { i ->
            var c = p.surfaceContainerLowest
            for (b in blobs) {
                val x = ((i % w).toFloat() / w - b.x) * 1.6f
                val y = (i / w).toFloat() / h - b.y
                val t = 1f - sqrt(x*x + y*y) / b.radius
                if (t > 0f) {
                    val k = t*t*(3f - 2f*t) * b.strength
                    c = Color(c.red + (b.color.red - c.red)*k, c.green + (b.color.green - c.green)*k,
                        c.blue + (b.color.blue - c.blue)*k)
                }
            }
            c.toArgb()
        }
        Bitmap.createBitmap(pixels, w, h, Bitmap.Config.ARGB_8888).asImageBitmap()
    }
    Image(bitmap, null, Modifier.fillMaxSize(), contentScale = ContentScale.Crop)
}

@Composable
internal fun FloatingSurface(modifier: Modifier, shape: Shape, content: @Composable () -> Unit) {
    if (!LocalGlass.current) {
        Box(modifier.shadow(Metrics.inset, shape).clip(shape).background(MaterialTheme.colorScheme.surfaceContainerHigh)) { content() }
        return
    }
    val capsule = RoundedCornerShape(playerRadius)
    if (Build.VERSION.SDK_INT >= 33 && liveGlass()) {
        // Не обрезаем саму линзу: вне контура шейдер рисует тень.
        Box(modifier) {
            Glass(Modifier.matchParentSize(), glassMaterial(playerRadius))
            Box(Modifier.clip(capsule)) { content() }
        }
    } else {
        Box(modifier.clip(capsule).background(MaterialTheme.colorScheme.surfaceContainerHigh.copy(.94f))) { content() }
    }
}
