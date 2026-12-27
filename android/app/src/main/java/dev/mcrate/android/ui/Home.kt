package dev.mcrate.android

import androidx.compose.animation.core.*
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.rounded.ArrowForward
import androidx.compose.material.icons.rounded.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlin.math.PI
import kotlin.math.sin

/// Ограничения витрины не распространяются на соответствующую страницу коллекции.
private const val SHELF_SIZE = 10
private const val PREVIEW_SIZE = 5

@Composable
internal fun HomePage(
    music: Music, list: LazyListState, padding: PaddingValues, actions: PageActions, search: () -> Unit,
) {
    val library = music.library
    val latest = library.history.firstOrNull() ?: library.likes.firstOrNull() ?: library.tracks.firstOrNull()
    val shelf = if (library.history.isNotEmpty()) CollectionKind.History else CollectionKind.Likes
    val recent = shelf.songs(library).take(SHELF_SIZE).distinctBy { it.id }
    LazyColumn(Modifier.fillMaxSize(), state = list, contentPadding = padding) {
        item { PageHeader("Mcrate", actions, brand = true) }
        item {
            Spotlight(latest, music.playback.active, if (latest == null) search else { { music.app.play(latest) } })
        }
        item { Shortcuts(library, actions) }
        if (recent.isNotEmpty()) {
            item { SectionHeader(if (shelf == CollectionKind.History) "Недавно слушали" else "Любимые", shelf, actions) }
            item {
                LazyRow(contentPadding = PaddingValues(horizontal = Metrics.gutter),
                    horizontalArrangement = Arrangement.spacedBy(Metrics.gap)) {
                    items(recent, key = { it.id }) { song -> AlbumTile(song) { music.app.play(song) } }
                }
            }
        }
        if (library.tracks.isNotEmpty()) {
            item { SectionHeader("На устройстве", CollectionKind.Local, actions) }
            trackList(music, library.tracks.take(PREVIEW_SIZE), "home")
        } else {
            item { ImportCard(actions.add) }
        }
    }
}

@Composable
private fun Spotlight(song: Song?, playing: Boolean, start: () -> Unit) {
    val colors = MaterialTheme.colorScheme
    val glass = LocalGlass.current
    val brush = if (glass) Brush.linearGradient(listOf(colors.primaryContainer.copy(.8f), colors.tertiary.copy(.24f)))
        else Brush.horizontalGradient(listOf(colors.primaryContainer, colors.primaryContainer))
    Box(Modifier.padding(horizontal = Metrics.gutter).fillMaxWidth().clip(RoundedCornerShape(Metrics.cardRadius))
        .background(brush)) {
        if (LocalAppearance.current.wave) SoundWave(Modifier.matchParentSize(), playing && !LocalReduceMotion.current)
        Row(Modifier.fillMaxWidth().padding(Metrics.gutter), verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(Metrics.gap)) {
            Column(Modifier.weight(1f)) {
                Text(if (song == null) "ПОИСК МУЗЫКИ" else "БЫСТРЫЙ ВЫБОР", style = MaterialTheme.typography.labelMedium,
                    color = colors.onPrimaryContainer, fontWeight = FontWeight.Bold)
                Spacer(Modifier.height(Metrics.inset))
                Text(song?.title ?: "Что послушаем?", style = MaterialTheme.typography.headlineSmall,
                    fontWeight = FontWeight.Bold, maxLines = 2, overflow = TextOverflow.Ellipsis)
                Text(song?.artist?.ifBlank { sourceName(song.source) } ?: "SoundCloud и YouTube Music",
                    style = MaterialTheme.typography.bodyMedium, maxLines = 1, overflow = TextOverflow.Ellipsis)
                Spacer(Modifier.height(Metrics.gutter))
                Button(onClick = start, modifier = Modifier.heightIn(min = Metrics.touch)) {
                    Icon(if (song == null) Icons.Rounded.Search else Icons.Rounded.PlayArrow, null)
                    Spacer(Modifier.width(Metrics.inset))
                    Text(if (song == null) "Найти музыку" else "Слушать")
                }
            }
            if (song != null) Cover(song.cover, Modifier.fillMaxWidth(.30f).widthIn(max = 142.dp).aspectRatio(1f), Metrics.gutter)
        }
    }
}

/// Декоративная волна как на ПК. Это не показания анализатора; на паузе нет таймера.
@Composable
private fun SoundWave(modifier: Modifier, playing: Boolean) {
    val tint = MaterialTheme.colorScheme.primary
    val phase = if (playing) rememberInfiniteTransition(label = "Волна").animateFloat(
        0f, (2 * PI).toFloat(), infiniteRepeatable(tween(4200, easing = LinearEasing)), label = "Фаза") else null
    Canvas(modifier) {
        val step = 6.dp.toPx()
        val center = size.height * .52f
        val t = phase?.value ?: 0f
        for (index in 0..(size.width / step).toInt()) {
            val x = index * step
            val u = x / size.width
            val wave = sin(14f * u + t) * .22f + sin(25f * u - t) * .15f + .49f
            val h = center * wave * u
            drawLine(tint.copy(alpha = u * u * .56f), Offset(x, center - h), Offset(x, center + h),
                step * .56f, StrokeCap.Round)
        }
    }
}

@Composable
private fun Shortcuts(library: LibraryState, actions: PageActions) {
    val colors = MaterialTheme.colorScheme
    Row(Modifier.fillMaxWidth().padding(horizontal = Metrics.gutter, vertical = Metrics.gap),
        horizontalArrangement = Arrangement.spacedBy(Metrics.inset)) {
        CollectionKind.entries.forEach { kind ->
            val color = if (kind == CollectionKind.Likes) colors.tertiary else colors.primary
            Column(Modifier.weight(1f).pressAction { actions.collection(kind) }.clip(RoundedCornerShape(Metrics.gutter))
                .background(colors.surfaceContainer.copy(if (LocalGlass.current) .72f else 1f)).padding(Metrics.gap)) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Icon(kind.icon, null, tint = color)
                    Spacer(Modifier.weight(1f))
                    Text("${kind.songs(library).size}", color = colors.onSurfaceVariant, style = MaterialTheme.typography.labelLarge)
                }
                Spacer(Modifier.height(Metrics.gap))
                Text(kind.title, style = MaterialTheme.typography.labelLarge, fontWeight = FontWeight.Bold, maxLines = 1, overflow = TextOverflow.Ellipsis)
            }
        }
    }
}

@Composable
private fun AlbumTile(song: Song, play: () -> Unit) {
    val width = 144.dp
    Column(Modifier.width(width).pressAction(action = play).clip(RoundedCornerShape(Metrics.inset))) {
        Cover(song.cover, Modifier.size(width), Metrics.gutter)
        SongLabel(song.title, song.artist, Modifier.padding(vertical = Metrics.inset))
    }
}

@Composable
private fun SectionHeader(title: String, kind: CollectionKind, actions: PageActions) {
    Row(Modifier.padding(start = Metrics.gutter, end = Metrics.inset, top = Metrics.inset),
        verticalAlignment = Alignment.CenterVertically) {
        Text(title, Modifier.weight(1f), style = MaterialTheme.typography.titleLarge, fontWeight = FontWeight.Bold)
        IconButton(onClick = { actions.collection(kind) }) {
            Icon(Icons.AutoMirrored.Rounded.ArrowForward, "Открыть: $title")
        }
    }
}

@Composable
private fun ImportCard(add: () -> Unit) {
    val colors = MaterialTheme.colorScheme
    Row(Modifier.padding(horizontal = Metrics.gutter, vertical = Metrics.inset).fillMaxWidth()
        .pressAction(action = add).clip(RoundedCornerShape(Metrics.cardRadius)).background(colors.secondaryContainer)
        .padding(Metrics.gutter), verticalAlignment = Alignment.CenterVertically) {
        Column(Modifier.weight(1f)) {
            Text("Музыка с устройства", style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.Bold)
            Text("Выбрать аудиофайлы", style = MaterialTheme.typography.bodyMedium, color = colors.onSecondaryContainer)
        }
        FilledIconButton(onClick = add) { Icon(Icons.Rounded.Add, "Добавить музыку") }
    }
}

@Composable
internal fun PageHeader(title: String, actions: PageActions, brand: Boolean = false) {
    Row(Modifier.fillMaxWidth().padding(start = Metrics.gutter, end = Metrics.gap, top = Metrics.gap, bottom = Metrics.gap),
        verticalAlignment = Alignment.CenterVertically) {
        if (brand) {
            Image(painterResource(R.drawable.ic_mcrate), null, Modifier.size(38.dp)
                .background(MaterialTheme.colorScheme.primary, CircleShape).padding(2.dp))
            Spacer(Modifier.width(Metrics.gap))
        }
        Text(title, Modifier.weight(1f), style = MaterialTheme.typography.headlineMedium, fontSize = 26.sp, fontWeight = FontWeight.Bold,
            overflow = TextOverflow.Ellipsis, maxLines = 1)
        IconButton(onClick = actions.add) { Icon(Icons.Rounded.Add, "Добавить музыку") }
        val source = remember { androidx.compose.foundation.interaction.MutableInteractionSource() }
        FilledTonalIconButton(onClick = actions.theme, modifier = Modifier.squish(pressProgress(source)), interactionSource = source) {
            Icon(Icons.Rounded.Settings, "Настройки")
        }
    }
}
