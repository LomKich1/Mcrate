package dev.mcrate.android

import androidx.compose.foundation.Image
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Add
import androidx.compose.material.icons.filled.PlayArrow
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.media3.common.Player
import kotlinx.coroutines.delay

private val colors = darkColorScheme(
    primary = Color(0xFFB9F468), onPrimary = Color(0xFF172407),
    background = Color(0xFF10110F), surface = Color(0xFF10110F),
    surfaceContainer = Color(0xFF242622), onSurfaceVariant = Color(0xFFBBBFB4),
)

private data class Playback(
    val titles: List<String> = emptyList(),
    val current: Int = 0,
    val active: Boolean = false,
    val error: Boolean = false,
)

private fun Player.snapshot() = Playback(
    titles = List(mediaItemCount) { getMediaItemAt(it).mediaMetadata.title?.toString() ?: "Аудиофайл" },
    current = currentMediaItemIndex,
    active = playWhenReady && playbackState != Player.STATE_ENDED && playerError == null,
    error = playerError != null,
)

@Composable
internal fun LibraryScreen(player: Player?, failed: Boolean, onAdd: () -> Unit) {
    var state by remember(player) { mutableStateOf(player?.snapshot() ?: Playback()) }
    DisposableEffect(player) {
        val listener = object : Player.Listener {
            override fun onEvents(player: Player, events: Player.Events) { state = player.snapshot() }
        }
        player?.addListener(listener)
        onDispose { player?.removeListener(listener) }
    }
    MaterialTheme(colorScheme = colors) {
        Scaffold(bottomBar = {
            if (player != null && state.titles.isNotEmpty()) MiniPlayer(player, state)
        }) { padding ->
            Column(Modifier.fillMaxSize().padding(padding).padding(horizontal = 20.dp)) {
                Row(Modifier.fillMaxWidth().padding(vertical = 20.dp), verticalAlignment = Alignment.CenterVertically) {
                    Text("Mcrate", Modifier.weight(1f), style = MaterialTheme.typography.headlineLarge, fontWeight = FontWeight.Bold)
                    if (state.titles.isNotEmpty()) FilledTonalIconButton(onClick = onAdd) {
                        Icon(Icons.Default.Add, "Добавить музыку")
                    }
                }
                when {
                    failed -> Text("Не удалось подключиться к плееру. Откройте приложение снова.")
                    player == null -> Box(Modifier.fillMaxSize(), Alignment.Center) { CircularProgressIndicator() }
                    state.titles.isEmpty() -> EmptyLibrary(onAdd)
                    else -> TrackList(state) { index ->
                        player.seekToDefaultPosition(index)
                        player.prepare()
                        player.play()
                    }
                }
            }
        }
    }
}

@Composable
private fun EmptyLibrary(onAdd: () -> Unit) {
    Column(Modifier.fillMaxSize().padding(bottom = 60.dp), Arrangement.Center, Alignment.CenterHorizontally) {
        Surface(shape = CircleShape, color = colors.primary) {
            Image(painterResource(R.drawable.ic_mcrate), null, Modifier.size(132.dp).padding(10.dp))
        }
        Spacer(Modifier.height(28.dp))
        Text("Ваша музыка", style = MaterialTheme.typography.headlineMedium, fontWeight = FontWeight.SemiBold)
        Text("Выберите треки на устройстве", Modifier.padding(top = 8.dp), color = colors.onSurfaceVariant)
        Spacer(Modifier.height(24.dp))
        Button(onClick = onAdd, modifier = Modifier.height(54.dp)) {
            Icon(Icons.Default.Add, null)
            Spacer(Modifier.width(8.dp))
            Text("Добавить музыку")
        }
    }
}

@Composable
private fun TrackList(state: Playback, onPlay: (Int) -> Unit) {
    Text("На устройстве  ·  ${state.titles.size}", Modifier.padding(vertical = 12.dp), color = colors.onSurfaceVariant)
    LazyColumn {
        itemsIndexed(state.titles) { index, title ->
            val color = if (state.current == index) colors.primary else colors.onSurface
            Row(Modifier.fillMaxWidth().clickable { onPlay(index) }.padding(vertical = 18.dp),
                verticalAlignment = Alignment.CenterVertically) {
                Text("${index + 1}", Modifier.width(40.dp), color = color)
                Text(title, color = color, maxLines = 2, overflow = TextOverflow.Ellipsis)
            }
        }
    }
}

@Composable
private fun MiniPlayer(player: Player, state: Playback) {
    Surface(Modifier.navigationBarsPadding().padding(12.dp), shape = RoundedCornerShape(28.dp), color = colors.surfaceContainer) {
        Column(Modifier.padding(horizontal = 16.dp, vertical = 12.dp)) {
            Text(state.titles.getOrNull(state.current).orEmpty(), maxLines = 1, overflow = TextOverflow.Ellipsis)
            if (state.error) Text("Не удалось открыть трек", color = colors.error)
            SeekBar(player, state)
            Row(Modifier.fillMaxWidth(), Arrangement.SpaceEvenly, Alignment.CenterVertically) {
                TextButton(onClick = { player.seekToPrevious() }) { Text("Назад") }
                Button(onClick = {
                    if (state.active) player.pause() else {
                        if (player.playbackState == Player.STATE_ENDED) player.seekToDefaultPosition()
                        player.prepare()
                        player.play()
                    }
                }) {
                    if (state.active) Text("Пауза") else Icon(Icons.Default.PlayArrow, "Играть")
                }
                TextButton(onClick = { player.seekToNextMediaItem() }, enabled = state.current < state.titles.lastIndex) {
                    Text("Далее")
                }
            }
        }
    }
}

@Composable
private fun SeekBar(player: Player, state: Playback) {
    var fraction by remember(player, state.current) { mutableFloatStateOf(0f) }
    var dragging by remember(player, state.current) { mutableStateOf(false) }
    var duration by remember(player, state.current) { mutableLongStateOf(0) }
    LaunchedEffect(player, state.current) {
        while (true) {
            duration = player.duration
            if (!dragging && duration > 0) fraction = (player.currentPosition.toFloat() / duration).coerceIn(0f, 1f)
            delay(350)
        }
    }
    Slider(value = fraction, enabled = duration > 0, onValueChange = { dragging = true; fraction = it },
        onValueChangeFinished = {
            if (duration > 0) player.seekTo((duration * fraction).toLong())
            dragging = false
        })
}
