package dev.mcrate.android

import androidx.compose.material3.Typography
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.*
import androidx.compose.ui.unit.sp

/// Quicksand 3.006, SIL OFL 1.1. Кириллицу, как в Lune 1.5.6, подбирает Android.
private val quicksand = FontFamily(
    Font(R.font.quicksand_regular, FontWeight.Normal),
    Font(R.font.quicksand_bold, FontWeight.Bold),
)

private fun style(size: Int, height: Int, tracking: Float = 0f, weight: FontWeight = FontWeight.Normal) =
    TextStyle(fontFamily = quicksand, fontWeight = weight, fontSize = size.sp, lineHeight = height.sp, letterSpacing = tracking.sp)

/// Масштаб текста настраивается поверх системного, не меняя высоту зон нажатия.
internal val mcrateType = Typography(
    displayLarge = style(57, 64, -.25f), displayMedium = style(45, 52), displaySmall = style(36, 44),
    headlineLarge = style(32, 40), headlineMedium = style(28, 36), headlineSmall = style(24, 32),
    titleLarge = style(22, 28), titleMedium = style(16, 24, .15f, FontWeight.Medium),
    titleSmall = style(14, 20, .1f, FontWeight.Medium),
    bodyLarge = style(16, 24, .5f), bodyMedium = style(14, 20, .25f), bodySmall = style(12, 16, .4f),
    labelLarge = style(14, 20, .1f, FontWeight.Medium), labelMedium = style(12, 16, .5f, FontWeight.Medium),
    labelSmall = style(11, 16, .5f, FontWeight.Medium),
)
