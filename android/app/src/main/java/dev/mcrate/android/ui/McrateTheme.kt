package dev.mcrate.android

import android.app.Activity
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.snap
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.TransformOrigin
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.platform.*
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.dp
import androidx.core.view.WindowCompat

/// Общая сетка экранов и плавающих элементов.
internal object Metrics {
    val gutter = 20.dp
    val gap = 12.dp
    val inset = 8.dp
    val touch = 48.dp
    val artwork = 52.dp
    val cardRadius = 28.dp
    val pageWidth = 760.dp
    val playerWidth = 500.dp
}

/// Палитры ПК dark_baseline, light_baseline и монохром.
private val dark = darkColorScheme(
    primary = Color(0xFFAAC7FF), onPrimary = Color(0xFF0A305F),
    primaryContainer = Color(0xFF284777), onPrimaryContainer = Color(0xFFD6E3FF),
    secondaryContainer = Color(0xFF3E4759), onSecondaryContainer = Color(0xFFDAE2F9),
    tertiary = Color(0xFFDDBCE0), tertiaryContainer = Color(0xFF583E5B), surfaceTint = Color(0xFFAAC7FF),
    background = Color(0xFF111318), surface = Color(0xFF111318), surfaceContainerLowest = Color(0xFF0C0E13),
    surfaceContainerLow = Color(0xFF191C20), surfaceContainer = Color(0xFF1D2024),
    surfaceContainerHigh = Color(0xFF282A2F), surfaceContainerHighest = Color(0xFF33353A),
    onSurface = Color(0xFFE2E2E9), onSurfaceVariant = Color(0xFFC4C6D0),
    outline = Color(0xFF8E9099), outlineVariant = Color(0xFF44474E),
)
private val light = lightColorScheme(
    primary = Color(0xFF415F91), onPrimary = Color.White, primaryContainer = Color(0xFFD6E3FF),
    onPrimaryContainer = Color(0xFF001B3E), secondaryContainer = Color(0xFFDAE2F9),
    onSecondaryContainer = Color(0xFF131C2B), tertiary = Color(0xFF705575), tertiaryContainer = Color(0xFFFAD8FD),
    background = Color(0xFFF9F9FF), surface = Color(0xFFF9F9FF), surfaceContainerLowest = Color.White,
    surfaceContainerLow = Color(0xFFF3F3FA), surfaceContainer = Color(0xFFEDEDF4),
    surfaceContainerHigh = Color(0xFFE7E8EE), surfaceContainerHighest = Color(0xFFE2E2E9),
    onSurface = Color(0xFF191C20), onSurfaceVariant = Color(0xFF44474E), surfaceTint = Color(0xFF415F91),
)
private val mono = dark.copy(
    primary = Color.White, onPrimary = Color.Black, primaryContainer = Color(0xFF333333), onPrimaryContainer = Color.White,
    secondaryContainer = Color(0xFF303030), onSecondaryContainer = Color.White, tertiary = Color(0xFFCCCCCC),
    tertiaryContainer = Color(0xFF3A3A3A), surfaceTint = Color.White, background = Color.Black, surface = Color.Black,
    surfaceContainerLowest = Color.Black, surfaceContainerLow = Color(0xFF101010), surfaceContainer = Color(0xFF181818),
    surfaceContainerHigh = Color(0xFF252525), surfaceContainerHighest = Color(0xFF383838), onSurface = Color.White,
    onSurfaceVariant = Color(0xFFCCCCCC), outline = Color.Gray, outlineVariant = Color.DarkGray,
)

@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
internal fun McrateTheme(content: @Composable (openTheme: () -> Unit) -> Unit) {
    val context = LocalContext.current
    val preferences = remember(context) { context.preferences() }
    var appearance by remember(preferences) { mutableStateOf(preferences.appearance()) }
    var open by rememberSaveable { mutableStateOf(false) }
    val view = LocalView.current
    val density = LocalDensity.current
    val colors = when (appearance.palette) {
        Palette.Dark -> dark
        Palette.Light -> light
        Palette.Mono -> mono
    }
    SideEffect {
        (context as? Activity)?.window?.let { window ->
            val bars = WindowCompat.getInsetsController(window, view)
            bars.isAppearanceLightStatusBars = colors == light
            bars.isAppearanceLightNavigationBars = colors == light
        }
    }
    CompositionLocalProvider(LocalAppearance provides appearance, LocalGlass provides appearance.glass,
        LocalReduceMotion provides !appearance.animations,
        LocalDensity provides Density(density.density, density.fontScale * appearance.text.factor)) {
        MaterialExpressiveTheme(colorScheme = colors, typography = mcrateType) {
            Surface(Modifier.fillMaxSize()) {
                val focus = LocalFocusManager.current
                Box(if (open) Modifier.clearAndSetSemantics {} else Modifier) {
                    content { focus.clearFocus(); open = true }
                }
                SettingsReveal(open) {
                    SettingsScreen({ open = false }) { updated ->
                        appearance = updated
                        preferences.save(updated)
                    }
                }
            }
        }
    }
}

/// Значок в правом верхнем углу раскрывается в экран; список под ним не теряет позицию.
@Composable
private fun SettingsReveal(open: Boolean, content: @Composable () -> Unit) {
    val spec = MaterialTheme.motionScheme.defaultSpatialSpec<Float>()
    val progress by animateFloatAsState(if (open) 1f else 0f, if (LocalReduceMotion.current) snap() else spec,
        label = "Раскрытие настроек")
    if (open || progress > 0f) {
        Box(Modifier.fillMaxSize(), contentAlignment = Alignment.TopEnd) {
            Surface(Modifier.fillMaxSize().graphicsLayer {
                val t = progress.coerceIn(0f, 1f)
                transformOrigin = TransformOrigin(.91f, .085f)
                scaleX = .10f + .90f * t
                scaleY = .05f + .95f * t
                alpha = (t * 2f).coerceAtMost(1f)
                shape = RoundedCornerShape(50 * (1f - t) / 100f * size.minDimension)
                clip = true
            }) { content() }
        }
    }
}
