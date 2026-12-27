package dev.mcrate.android

import androidx.compose.animation.*
import androidx.compose.animation.core.animateDpAsState
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.blur
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.media3.common.MediaItem
import androidx.media3.common.Player
import kotlinx.coroutines.delay

/// Снимок меняется по событиям Media3. Ход времени перерисовывает только индикатор.
internal data class Playback(
    val item: MediaItem? = null,
    val active: Boolean = false,
    val buffering: Boolean = false,
    val error: Boolean = false,
    val previous: Boolean = false,
    val next: Boolean = false,
    val repeat: Int = Player.REPEAT_MODE_OFF,
    val shuffle: Boolean = false,
    val seekable: Boolean = false,
)

private fun Player.snapshot() = Playback(
    item = currentMediaItem,
    active = playWhenReady && playbackState != Player.STATE_ENDED && playerError == null,
    buffering = playbackState == Player.STATE_BUFFERING,
    error = playerError != null,
    previous = isCommandAvailable(Player.COMMAND_SEEK_TO_PREVIOUS),
    next = isCommandAvailable(Player.COMMAND_SEEK_TO_NEXT_MEDIA_ITEM) && hasNextMediaItem(),
    repeat = repeatMode,
    shuffle = shuffleModeEnabled,
    seekable = isCommandAvailable(Player.COMMAND_SEEK_IN_CURRENT_MEDIA_ITEM),
)

@Composable
internal fun rememberPlayback(player: Player?): Playback {
    var state by remember(player) { mutableStateOf(player?.snapshot() ?: Playback()) }
    DisposableEffect(player) {
        val listener = object : Player.Listener {
            override fun onEvents(player: Player, events: Player.Events) { state = player.snapshot() }
        }
        player?.addListener(listener)
        onDispose { player?.removeListener(listener) }
    }
    return state
}

@Composable
internal fun MiniPlayer(music: Music, player: Player, expand: () -> Unit) {
    val state = music.playback
    val shape = RoundedCornerShape(Metrics.cardRadius)
    FloatingSurface(Modifier.fillMaxWidth().height(miniHeight), shape) {
        Box(Modifier.fillMaxSize().clickable(onClickLabel = "Открыть плеер", onClick = expand)) {
            Row(Modifier.fillMaxSize().padding(horizontal = Metrics.gap), verticalAlignment = Alignment.CenterVertically) {
                PlayerCover(music, Modifier.size(Metrics.artwork), Metrics.gutter)
                PlayerTitle(music, Modifier.weight(1f).padding(horizontal = Metrics.gap))
                PlayButton(player, state, large = false)
                NextButton(player, state)
            }
            Box(Modifier.align(Alignment.BottomCenter).padding(horizontal = Metrics.gutter)) {
                Timeline(player, state, compact = true)
            }
        }
    }
}

@Composable
internal fun PlayerOverlay(visible: Boolean, music: Music, player: Player, close: () -> Unit) {
    AnimatedVisibility(visible, enter = slideInVertically { it } + fadeIn(), exit = slideOutVertically { it } + fadeOut()) {
        // Surface перехватывает касания, чтобы они не попадали в список под плеером.
        Surface(Modifier.fillMaxSize()) {
            val colors = MaterialTheme.colorScheme
            if (LocalGlass.current && android.os.Build.VERSION.SDK_INT >= 31) {
                PlayerCover(music, Modifier.fillMaxSize().blur(48.dp), 0.dp)
            }
            val backdrop = Brush.verticalGradient(listOf(colors.primaryContainer.copy(.8f), colors.surface.copy(.97f)))
            Column(Modifier.fillMaxSize().background(backdrop).safeDrawingPadding(),
                horizontalAlignment = Alignment.CenterHorizontally) {
                Row(Modifier.widthIn(max = Metrics.pageWidth).fillMaxWidth().padding(Metrics.inset),
                    verticalAlignment = Alignment.CenterVertically) {
                    IconButton(onClick = close) { Icon(Icons.Rounded.KeyboardArrowDown, "Свернуть плеер") }
                    Text("Сейчас играет", Modifier.weight(1f), style = MaterialTheme.typography.titleMedium,
                        fontWeight = FontWeight.SemiBold, textAlign = androidx.compose.ui.text.style.TextAlign.Center)
                    Spacer(Modifier.width(Metrics.touch))
                }
                PlayerBody(music, player)
            }
        }
    }
}

/// При повороте обложка и управление располагаются рядом; крупный шрифт не отрезает кнопки.
@Composable
private fun PlayerBody(music: Music, player: Player) {
    val scale by animateFloatAsState(if (music.playback.active) 1f else .91f, label = "Винил")
    BoxWithConstraints(Modifier.widthIn(max = Metrics.pageWidth).fillMaxSize().padding(horizontal = Metrics.gutter)) {
        val landscape = maxWidth > maxHeight && maxWidth >= 520.dp
        val side = if (landscape) minOf(maxWidth * .4f, maxHeight - Metrics.gutter)
            else minOf(maxWidth, maxHeight * .54f, 420.dp)
        val artwork: @Composable () -> Unit = {
            PlayerCover(music, Modifier.size(side.coerceAtLeast(0.dp)).graphicsLayer { scaleX = scale; scaleY = scale },
                Metrics.cardRadius)
        }
        if (landscape) {
            Row(Modifier.fillMaxSize(), verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(Metrics.gutter)) {
                artwork()
                Column(Modifier.weight(1f).verticalScroll(rememberScrollState())) { PlayerControls(music, player) }
            }
        } else {
            Column(Modifier.widthIn(max = Metrics.playerWidth).align(Alignment.Center).fillMaxSize()
                .verticalScroll(rememberScrollState()), horizontalAlignment = Alignment.CenterHorizontally,
                verticalArrangement = Arrangement.SpaceEvenly) {
                artwork()
                PlayerControls(music, player)
            }
        }
    }
}

@Composable
private fun PlayerTitle(music: Music, modifier: Modifier, large: Boolean = false) {
    val metadata = music.playback.item?.mediaMetadata
    val artist = when {
        music.playback.error -> "Не удалось открыть трек"
        music.playback.buffering -> "Загрузка…"
        else -> music.current?.artist ?: metadata?.artist?.toString().orEmpty()
    }
    val title = music.current?.title ?: metadata?.title?.toString().orEmpty()
    SongLabel(title, artist, modifier, large = large)
}

@Composable
private fun PlayerControls(music: Music, player: Player) {
    val state = music.playback
    Column(Modifier.fillMaxWidth().padding(vertical = Metrics.gap), verticalArrangement = Arrangement.spacedBy(Metrics.gap)) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            PlayerTitle(music, Modifier.weight(1f), large = true)
            music.current?.let { LikeButton(music, it) }
        }
        Timeline(player, state, compact = false, knownDuration = music.current?.duration)
        Row(Modifier.fillMaxWidth(), Arrangement.SpaceEvenly, Alignment.CenterVertically) {
            IconToggleButton(state.shuffle, { player.shuffleModeEnabled = it },
                enabled = player.isCommandAvailable(Player.COMMAND_SET_SHUFFLE_MODE)) {
                Icon(Icons.Rounded.Shuffle, "Перемешать")
            }
            IconButton(onClick = { player.seekToPrevious() }, enabled = state.previous) {
                Icon(Icons.Rounded.SkipPrevious, "Предыдущий трек", Modifier.size(32.dp))
            }
            PlayButton(player, state, large = true)
            NextButton(player, state)
            RepeatButton(player, state.repeat)
        }
    }
}

@Composable
private fun NextButton(player: Player, state: Playback) {
    IconButton(onClick = { player.seekToNextMediaItem() }, enabled = state.next) {
        Icon(Icons.Rounded.SkipNext, "Следующий трек", Modifier.size(32.dp))
    }
}

@Composable
private fun RepeatButton(player: Player, mode: Int) {
    val label = when (mode) {
        Player.REPEAT_MODE_ALL -> "Повтор очереди"
        Player.REPEAT_MODE_ONE -> "Повтор трека"
        else -> "Повтор выключен"
    }
    IconToggleButton(mode != Player.REPEAT_MODE_OFF, onCheckedChange = {
        player.repeatMode = when (mode) {
            Player.REPEAT_MODE_OFF -> Player.REPEAT_MODE_ALL
            Player.REPEAT_MODE_ALL -> Player.REPEAT_MODE_ONE
            else -> Player.REPEAT_MODE_OFF
        }
    }, enabled = player.isCommandAvailable(Player.COMMAND_SET_REPEAT_MODE)) {
        Icon(if (mode == Player.REPEAT_MODE_ONE) Icons.Rounded.RepeatOne else Icons.Rounded.Repeat, label)
    }
}

@Composable
private fun PlayButton(player: Player, state: Playback, large: Boolean) {
    val radius by animateDpAsState(if (state.active) 16.dp else 42.dp, label = "Форма кнопки")
    val diameter = if (large) 76.dp else Metrics.touch
    FilledIconButton(modifier = Modifier.size(diameter), shape = RoundedCornerShape(radius), onClick = {
        if (state.active) player.pause() else {
            if (player.playbackState == Player.STATE_ENDED) player.seekToDefaultPosition()
            if (player.playbackState == Player.STATE_IDLE) player.prepare()
            player.play()
        }
    }) {
        Icon(if (state.active) Icons.Rounded.Pause else Icons.Rounded.PlayArrow,
            if (state.active) "Пауза" else "Играть", Modifier.size(diameter * .56f))
    }
}

/// Не двигаем ползунок за пальцем таймером. При смене mediaId незавершённый жест сбрасывается.
@Composable
private fun Timeline(player: Player, state: Playback, compact: Boolean, knownDuration: Long? = null) {
    val id = state.item?.mediaId
    var duration by remember(player, id) { mutableLongStateOf(player.duration) }
    var position by remember(player, id) { mutableLongStateOf(player.currentPosition) }
    var drag by remember(player, id) { mutableStateOf<Float?>(null) }
    LaunchedEffect(player, state) {
        do {
            duration = player.duration
            position = player.currentPosition
            delay(350)
        } while (state.active || state.buffering)
    }
    val fraction = drag ?: if (duration > 0) (position.toFloat() / duration).coerceIn(0f, 1f) else 0f
    if (compact) {
        if (state.buffering) LinearProgressIndicator(Modifier.fillMaxWidth())
        else LinearProgressIndicator(progress = { fraction }, modifier = Modifier.fillMaxWidth(), drawStopIndicator = {})
    } else {
        Column {
            Slider(value = fraction, onValueChange = { drag = it }, enabled = duration > 0 && state.seekable,
                modifier = Modifier.semantics { contentDescription = "Позиция трека" }, onValueChangeFinished = {
                    if (duration > 0 && player.currentMediaItem?.mediaId == id) drag?.let {
                        position = (duration * it).toLong()
                        player.seekTo(position)
                    }
                    drag = null
                })
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
                Text(timestamp(drag?.let { (it * duration).toLong() } ?: position), style = MaterialTheme.typography.labelLarge)
                val length = duration.takeIf { it > 0 } ?: knownDuration?.takeIf { it > 0 } ?: -1L
                Text(timestamp(length), style = MaterialTheme.typography.labelLarge)
            }
        }
    }
}
