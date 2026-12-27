package dev.mcrate.android

import android.os.Build
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Opacity
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.blur
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import coil3.compose.AsyncImage
import dev.mcrate.glass.*
import kotlin.math.abs
import kotlin.math.roundToInt

@Composable
internal fun PhotoBackground(a: Appearance) {
    val p = MaterialTheme.colorScheme
    val tone = if (a.brightness > 0) Color.White else Color.Black
    Box(Modifier.fillMaxSize().clip(RoundedCornerShape(0.dp))) {
        AsyncImage(a.photo, null, Modifier.fillMaxSize().blur(a.photoBlur.dp), contentScale = ContentScale.Crop)
        Spacer(Modifier.matchParentSize().background(tone.copy(abs(a.brightness))).background(p.surface.copy(.62f)))
    }
}

@Composable
internal fun GlassOptions(a: Appearance, change: Change) {
    if (Build.VERSION.SDK_INT >= 33) {
        val style = glassMaterial(32.dp)
        val p = MaterialTheme.colorScheme
        Box(Modifier.fillMaxWidth().height(116.dp).clip(RoundedCornerShape(Metrics.cardRadius))) {
            LiveBackdrop(style.blur, a.quality, content = {
                Spacer(Modifier.fillMaxSize().background(Brush.linearGradient(listOf(p.primary, p.surface, p.tertiary, p.surface))))
            }) {
                Glass(Modifier.align(Alignment.Center).fillMaxWidth(.75f).height(64.dp), style)
                Text("Mcrate", Modifier.align(Alignment.Center), style = MaterialTheme.typography.headlineSmall)
            }
        }
    }
    Choices("Качество живого фона", listOf("Полное", "Баланс", "Быстро"), a.quality.ordinal) {
        change(a.copy(quality = LiveBackdropQuality.entries[it]))
    }
    SettingsGroup("Оптика", Setting(Icons.Rounded.Opacity, "Уменьшить прозрачность",
        "Плотный фон без преломления и подвижных бликов", a.quiet) { change(a.copy(quiet = !a.quiet)) })
    Optic.entries.forEach { option ->
        val hidden = (a.quiet && option in listOf(Optic.Bend, Optic.Chroma, Optic.Opacity)) ||
            (option == Optic.Pointer && (!a.animations || a.quiet))
        if (!hidden) key(option) {
            Adjustment(option.title, a[option], option.range) { change(a.copy(optics = a.optics + (option to it))) }
        }
    }
    FilledTonalButton(onClick = { change(a.resetMaterial()) }, modifier = Modifier.fillMaxWidth()) {
        Text("Сбросить материал стекла")
    }
}

/// Промежуточные значения живут в слайдере: не пересоздаём граф рендера на каждом пикселе жеста.
@Composable
internal fun Adjustment(title: String, value: Float, range: ClosedFloatingPointRange<Float>, commit: (Float) -> Unit) {
    var drag by remember(value) { mutableStateOf<Float?>(null) }
    val current = drag ?: value
    Column {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text(title, Modifier.weight(1f), style = MaterialTheme.typography.titleSmall)
            Text(if (range.endInclusive > 2f) "%.1f".format(current) else "${(current * 100).roundToInt()} %",
                color = MaterialTheme.colorScheme.primary, style = MaterialTheme.typography.labelLarge)
        }
        val slider = remember(range) { SliderState(current, trackRange = range) }
        slider.value = current
        Slider(state = slider, onValueChange = { drag = it },
            modifier = Modifier.semantics { contentDescription = title }, onValueChangeFinished = {
                drag?.let(commit)
                drag = null
            })
    }
}
