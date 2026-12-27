package dev.mcrate.android

import android.app.Activity
import android.content.Context
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Palette
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.font.FontWeight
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

/// Базовая тёмная схема ScheduleApp и Material 3 на ПК.
private val expressive = darkColorScheme(
    primary = Color(0xFFAAC7FF), onPrimary = Color(0xFF0A305F),
    primaryContainer = Color(0xFF284777), onPrimaryContainer = Color(0xFFD6E3FF),
    secondaryContainer = Color(0xFF3E4759), onSecondaryContainer = Color(0xFFDAE2F9),
    tertiary = Color(0xFFDDBCE0), surfaceTint = Color(0xFFAAC7FF),
    background = Color(0xFF111318), surface = Color(0xFF111318),
    surfaceContainerLow = Color(0xFF191C20), surfaceContainer = Color(0xFF1D2024),
    surfaceContainerHigh = Color(0xFF282A2F), surfaceContainerHighest = Color(0xFF33353A),
    onSurface = Color(0xFFE2E2E9), onSurfaceVariant = Color(0xFFC4C6D0),
    outline = Color(0xFF8E9099), outlineVariant = Color(0xFF44474F),
)

/// Более холодный фон оставляет запас контраста для бликов и обложек под стеклом.
private val liquid = expressive.copy(
    primary = Color(0xFF9CF2DE), onPrimary = Color(0xFF002A27),
    primaryContainer = Color(0xFF144647), onPrimaryContainer = Color(0xFFBDFFF3),
    secondaryContainer = Color(0xFF2D4855), onSecondaryContainer = Color(0xFFD1F6FF),
    tertiary = Color(0xFFCAB2FF), surfaceTint = Color(0xFF9CF2DE),
    background = Color(0xFF0C101A), surface = Color(0xFF0C101A),
    surfaceContainerLow = Color(0xFF141D29), surfaceContainer = Color(0xFF1B2735),
    surfaceContainerHigh = Color(0xFF263445), surfaceContainerHighest = Color(0xFF364455),
    onSurface = Color(0xFFF2F7FF), onSurfaceVariant = Color(0xFFC0CFDF),
    outline = Color(0xFF8599AE), outlineVariant = Color(0xFF3E5267),
)

/// Выбор сохраняется локально и не относится к состоянию аудиодвижка.
internal val LocalGlass = staticCompositionLocalOf { false }

@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
internal fun McrateTheme(content: @Composable (openTheme: () -> Unit) -> Unit) {
    val context = LocalContext.current
    val settings = remember { context.getSharedPreferences("appearance", Context.MODE_PRIVATE) }
    var glass by remember { mutableStateOf(settings.getBoolean("glass", false)) }
    var choosing by remember { mutableStateOf(false) }
    val view = LocalView.current
    // Обе палитры тёмные даже при светлой теме Android.
    SideEffect {
        (context as? Activity)?.window?.let { window ->
            val bars = WindowCompat.getInsetsController(window, view)
            bars.isAppearanceLightStatusBars = false
            bars.isAppearanceLightNavigationBars = false
        }
    }
    CompositionLocalProvider(LocalGlass provides glass) {
        MaterialExpressiveTheme(colorScheme = if (glass) liquid else expressive) {
            Surface(Modifier.fillMaxSize()) {
                content { choosing = true }
                if (choosing) ThemeDialog({ choosing = false }) { selected ->
                    glass = selected
                    settings.edit().putBoolean("glass", selected).apply()
                    choosing = false
                }
            }
        }
    }
}

@Composable
private fun ThemeDialog(dismiss: () -> Unit, choose: (Boolean) -> Unit) {
    AlertDialog(
        onDismissRequest = dismiss,
        icon = { Icon(Icons.Rounded.Palette, null) },
        title = { Text("Оформление") },
        text = {
            Column(Modifier.selectableGroup()) {
                listOf(false, true).forEach { glass ->
                    val selected = glass == LocalGlass.current
                    Row(
                        Modifier.fillMaxWidth().selectable(selected, role = Role.RadioButton) { choose(glass) }
                            .padding(vertical = Metrics.gap),
                        horizontalArrangement = Arrangement.spacedBy(Metrics.gap),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        val scheme = if (glass) liquid else expressive
                        Box(Modifier.size(Metrics.gutter).background(scheme.primary, CircleShape))
                        Text(if (glass) "Liquid Glass" else "Material 3 Expressive", Modifier.weight(1f),
                            style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold)
                        RadioButton(selected, onClick = null)
                    }
                }
            }
        },
        confirmButton = { TextButton(onClick = dismiss) { Text("Закрыть") } },
    )
}
