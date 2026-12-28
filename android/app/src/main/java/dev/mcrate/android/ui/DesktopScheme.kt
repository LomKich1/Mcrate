package dev.mcrate.android

import androidx.compose.material3.*
import androidx.compose.ui.graphics.Color
import uniffi.mcrate_ffi.themeColors

private fun UInt.color() = Color(toInt())

/** Цвета приходят в ARGB из того же генератора, что использует ПК. */
internal fun Appearance.desktopScheme(): ColorScheme = with(themeColors(palette.name, accent.toUInt(), customDark, glass)) {
    val base = if (dark) darkColorScheme() else lightColorScheme()
    base.copy(
        primary = primary.color(), onPrimary = onPrimary.color(), inversePrimary = inversePrimary.color(),
        primaryContainer = primaryContainer.color(), onPrimaryContainer = onPrimaryContainer.color(),
        secondary = secondary.color(), onSecondary = onSecondary.color(),
        secondaryContainer = secondaryContainer.color(), onSecondaryContainer = onSecondaryContainer.color(),
        tertiary = tertiary.color(), onTertiary = onTertiary.color(),
        tertiaryContainer = tertiaryContainer.color(), onTertiaryContainer = onTertiaryContainer.color(),
        error = error.color(), onError = onError.color(), errorContainer = errorContainer.color(), onErrorContainer = onErrorContainer.color(),
        background = background.color(), onBackground = onBackground.color(), surface = surface.color(), onSurface = onSurface.color(),
        surfaceVariant = surfaceVariant.color(), onSurfaceVariant = onSurfaceVariant.color(), surfaceTint = surfaceTint.color(),
        surfaceDim = surfaceDim.color(), surfaceBright = surfaceBright.color(), inverseSurface = inverseSurface.color(),
        inverseOnSurface = inverseOnSurface.color(), outline = outline.color(), outlineVariant = outlineVariant.color(), scrim = scrim.color(),
        surfaceContainerLowest = surfaceContainerLowest.color(), surfaceContainerLow = surfaceContainerLow.color(),
        surfaceContainer = surfaceContainer.color(), surfaceContainerHigh = surfaceContainerHigh.color(),
        surfaceContainerHighest = surfaceContainerHighest.color(),
        primaryFixed = primaryFixed.color(), primaryFixedDim = primaryFixedDim.color(),
        onPrimaryFixed = onPrimaryFixed.color(), onPrimaryFixedVariant = onPrimaryFixedVariant.color(),
        secondaryFixed = secondaryFixed.color(), secondaryFixedDim = secondaryFixedDim.color(),
        onSecondaryFixed = onSecondaryFixed.color(), onSecondaryFixedVariant = onSecondaryFixedVariant.color(),
        tertiaryFixed = tertiaryFixed.color(), tertiaryFixedDim = tertiaryFixedDim.color(),
        onTertiaryFixed = onTertiaryFixed.color(), onTertiaryFixedVariant = onTertiaryFixedVariant.color(),
    )
}
