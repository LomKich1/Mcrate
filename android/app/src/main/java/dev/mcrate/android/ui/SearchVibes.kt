package dev.mcrate.android

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.rounded.MenuBook
import androidx.compose.material.icons.rounded.*
import androidx.compose.material3.*
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.lerp
import androidx.compose.ui.graphics.luminance
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp

private data class Vibe(val title: String, val query: String, val icon: ImageVector)
private val vibes = with(Icons.Rounded) { listOf(
    Vibe("Хип-хоп", "Hip Hop Rap", Mic), Vibe("Электроника", "Electronic", GraphicEq),
    Vibe("Поп", "Pop", AutoAwesome), Vibe("R&B", "R&B", Headphones),
    Vibe("Для отдыха", "Chill", Spa), Vibe("Вечеринка", "Party dance", Celebration),
    Vibe("Тренировка", "Workout", FitnessCenter), Vibe("Техно", "Techno", Album),
    Vibe("Хаус", "House music", Equalizer), Vibe("Для учёбы", "Lo-fi study", Icons.AutoMirrored.Rounded.MenuBook),
    Vibe("Инди", "Indie", WbSunny), Vibe("Рок", "Rock", ElectricBolt),
    Vibe("Джаз", "Jazz", Piano), Vibe("В дороге", "Road trip", DirectionsCar),
    Vibe("Метал", "Heavy metal", Whatshot), Vibe("Классика", "Classical music", MusicNote),
    Vibe("Фонк", "Phonk", Speed), Vibe("Соул", "Soul", Favorite),
    Vibe("Латино", "Latin music", LocalFlorist), Vibe("Для сна", "Ambient sleep", Bedtime),
) }

@Composable
internal fun SearchHeading(title: String) {
    Text(title, Modifier.padding(horizontal = Metrics.gutter, vertical = Metrics.gap),
        style = MaterialTheme.typography.titleLarge, fontWeight = FontWeight.Bold)
}

internal fun LazyListScope.vibeGrid(search: (String) -> Unit) {
    item { SearchHeading("Жанры и настроения") }
    // Четыре карточки образуют одну полосу с разной высотой стыков в колонках.
    items(vibes.size / 4, key = { "vibes:$it" }) { group ->
        Row(Modifier.fillMaxWidth().padding(horizontal = Metrics.gutter).padding(bottom = Metrics.inset),
            horizontalArrangement = Arrangement.spacedBy(Metrics.inset)) {
            repeat(2) { column ->
                Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(Metrics.inset)) {
                    repeat(2) { row ->
                        val index = group * 4 + row * 2 + column
                        VibeTile(index, (column + row + group) % 2 == 0, search)
                    }
                }
            }
        }
    }
}

@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
private fun VibeTile(index: Int, tall: Boolean, search: (String) -> Unit) {
    val vibe = vibes[index]
    val scheme = MaterialTheme.colorScheme
    val dark = scheme.surface.luminance() < .5f
    val tone = when (index % 7) {
        0 -> scheme.primary
        1 -> Color(0xFFFF7699)
        2 -> Color(0xFFFFC245)
        3 -> Color(0xFF36C8B5)
        4 -> scheme.tertiary
        5 -> Color(0xFF91A8FF)
        else -> Color(0xFF80CE75)
    }
    val ink = lerp(tone, if (dark) Color.White else Color.Black, if (dark) .12f else .4f)
    val motif = when (index % 6) {
        0 -> MaterialShapes.Cookie9Sided
        1 -> MaterialShapes.SoftBurst
        2 -> MaterialShapes.Flower
        3 -> MaterialShapes.PuffyDiamond
        4 -> MaterialShapes.Clover4Leaf
        else -> MaterialShapes.Sunny
    }.toShape()
    val size = if (tall) 94.dp else 60.dp
    Box(Modifier.fillMaxWidth().heightIn(min = if (tall) 152.dp else 108.dp)
        .pressAction(shape = RoundedCornerShape(26.dp)) { search(vibe.query) }
        .background(lerp(scheme.surfaceContainer, tone, if (dark) .17f else .23f))) {
        repeat(4) { layer ->
            Box(Modifier.align(Alignment.BottomEnd).offset(x = (-18 * layer).dp, y = 5.dp)
                .size(size).rotate(-12f + layer * 12f).background(ink.copy(alpha = .13f), motif))
        }
        Box(Modifier.align(Alignment.BottomEnd).offset((-6).dp, 2.dp).size(size).rotate(-12f).background(ink, motif),
            contentAlignment = Alignment.Center) {
            Icon(vibe.icon, null, Modifier.size(size * .49f), tint = if (ink.luminance() > .18f) Color.Black else Color.White)
        }
        Text(vibe.title, Modifier.padding(horizontal = 14.dp, vertical = 12.dp).padding(bottom = size - 14.dp),
            style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.Bold, color = scheme.onSurface)
    }
}
