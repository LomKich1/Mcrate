package dev.mcrate.android

import androidx.compose.animation.*
import androidx.compose.animation.core.animateDpAsState
import androidx.compose.animation.core.tween
import androidx.compose.animation.core.CubicBezierEasing
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.input.nestedscroll.nestedScroll
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.layout.positionInRoot
import androidx.compose.ui.semantics.dismiss
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.animation.core.snap
import androidx.compose.foundation.background
import androidx.compose.foundation.basicMarquee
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
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.graphics.vector.VectorPath
import dev.mcrate.glass.Glass
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.media3.common.MediaItem
import androidx.media3.common.Player
import kotlinx.coroutines.delay

/// Снимок меняется по событиям Media3. Ход времени перерисовывает только индикатор.
internal data class Playback(
    val item: MediaItem? = null,
    val index: Int = 0,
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
    index = currentMediaItemIndex,
    active = playWhenReady && playbackState != Player.STATE_ENDED && playerError == null,
    buffering = playbackState == Player.STATE_BUFFERING,
    error = playerError != null,
    previous = isCommandAvailable(Player.COMMAND_SEEK_TO_PREVIOUS_MEDIA_ITEM) && hasPreviousMediaItem(),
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
internal fun MiniPlayer(motion: PlayerMotion, music: Music, player: Player, expand: () -> Unit) {
    val state = music.playback
    val title = music.current?.title ?: state.item?.mediaMetadata?.title?.toString().orEmpty()
    val shape = RoundedCornerShape(miniHeight / 2)
    val layer = Modifier.fillMaxWidth().height(miniHeight)
        .onGloballyPositioned { coordinates ->
            val top = coordinates.positionInRoot().y
            if (top > 0f) motion.anchor = top
        }.graphicsLayer {
            translationY = -motion.progress * motion.anchor
            alpha = motion.miniAlpha
        }.testTag("miniPlayer").pullPlayer(motion)
    FloatingSurface(layer, shape) {
        Row(Modifier.fillMaxSize().clip(shape).clickable(onClickLabel = "Открыть плеер", onClick = expand)
            .padding(horizontal = Metrics.gap), verticalAlignment = Alignment.CenterVertically) {
            RingButton(player, state, music.current?.duration)
            Text(title.ifBlank { "Без названия" }, Modifier.weight(1f).padding(horizontal = Metrics.gap),
                style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.Bold,
                maxLines = 1, overflow = TextOverflow.Ellipsis)
            NextButton(player, state)
            music.current?.let { LikeButton(music, it) }
        }
    }
}

/// У прогрессивного потока Media3 может сообщать лишь длительность уже прочитанной части.
internal fun Playback.trackDuration(known: Long?, measured: Long): Long =
    item?.mediaMetadata?.durationMs?.takeIf { it > 0 } ?: known?.takeIf { it > 0 } ?: measured

@Composable
private fun RingButton(player: Player, state: Playback, knownDuration: Long?) {
    var progress by remember(player, state.item) { mutableFloatStateOf(0f) }
    LaunchedEffect(player, state, knownDuration) {
        do {
            val duration = state.trackDuration(knownDuration, player.duration)
            progress = if (duration > 0) (player.currentPosition.toFloat() / duration).coerceIn(0f, 1f) else 0f
            delay(125)
        } while (state.active || state.buffering)
    }
    val ring = Modifier.size(56.dp)
    Box(ring, contentAlignment = Alignment.Center) {
        if (!state.buffering) CircularProgressIndicator({ progress }, ring, strokeWidth = 3.dp,
            trackColor = MaterialTheme.colorScheme.onSurface.copy(.14f), gapSize = 0.dp)
        PlayButton(player, state, large = false)
    }
}

@Composable
internal fun PlayerOverlay(motion: PlayerMotion, music: Music, player: Player, artist: (Song) -> Unit = {}, close: () -> Unit) {
    Surface(Modifier.fillMaxSize().graphicsLayer {
            translationY = motion.sheetTop
            alpha = motion.sheetAlpha
            val corner = 30.dp * ((1f - motion.progress) / .15f).coerceIn(0f, 1f)
            shape = RoundedCornerShape(topStart = corner, topEnd = corner)
            clip = corner > 0.dp
        }.testTag("fullPlayer").semantics { dismiss { close(); true } }
        .nestedScroll(motion.scroll).pullPlayer(motion)) {
        Backdrop(content = {}) {
            Box(Modifier.fillMaxSize().graphicsLayer { alpha = motion.contentAlpha }.safeDrawingPadding()) {
                PlayerBody(music, player) { song -> artist(song); close() }
                Box(Modifier.fillMaxWidth().height(Metrics.touch).padding(horizontal = Metrics.inset)) {
                    Spacer(Modifier.align(Alignment.Center).size(38.dp, 4.dp)
                        .background(MaterialTheme.colorScheme.outline, RoundedCornerShape(2.dp)))
                    music.current?.let { song ->
                        Box(Modifier.align(Alignment.CenterEnd)) { TrackMenu(music, song, null) }
                    }
                }
            }
        }
    }
}

/// При повороте обложка и управление располагаются рядом; крупный шрифт не отрезает кнопки.
@Composable
private fun PlayerBody(music: Music, player: Player, artist: (Song) -> Unit) {
    var lyrics by rememberSaveable { mutableStateOf(false) }
    val skip = remember(player) { TrackSkip(player) }
    val scale by animateFloatAsState(if (music.playback.active || LocalReduceMotion.current) 1f else .91f, label = "Винил")
    BoxWithConstraints(Modifier.widthIn(max = Metrics.pageWidth).fillMaxSize().padding(horizontal = Metrics.gutter)) {
        val available = maxHeight - Metrics.touch
        val landscape = maxWidth > available && maxWidth >= 520.dp
        val side = if (landscape) minOf(maxWidth * .4f, available - Metrics.gutter)
            else minOf(maxWidth, available * .54f, 420.dp)
        val artwork: @Composable () -> Unit = {
            val song = music.current
            val frame = Modifier.size(side.coerceAtLeast(0.dp))
            ArtworkTransition(lyrics && song != null, frame, cover = {
                PlayerCover(music, skip, !lyrics, scale, Modifier.fillMaxSize(),
                    if (LocalGlass.current) side.coerceAtLeast(0.dp) * .08f else Metrics.cardRadius)
            }) {
                if (song != null) LyricsPane(music.app, song, player, Modifier.fillMaxSize(), lyrics)
            }
        }
        if (landscape) {
            Row(Modifier.fillMaxSize().padding(top = Metrics.touch), verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(Metrics.gutter)) {
                artwork()
                Column(Modifier.weight(1f).verticalScroll(rememberScrollState())) { PlayerControls(music, player, skip, lyrics, artist) { lyrics = !lyrics } }
            }
        } else {
            Column(Modifier.widthIn(max = Metrics.playerWidth).align(Alignment.Center).fillMaxSize()
                .verticalScroll(rememberScrollState()).padding(top = Metrics.touch), horizontalAlignment = Alignment.CenterHorizontally,
                verticalArrangement = Arrangement.SpaceEvenly) {
                artwork()
                PlayerControls(music, player, skip, lyrics, artist) { lyrics = !lyrics }
            }
        }
    }
}

/// Обе стороны используют один ход: повторное нажатие разворачивает переход с текущего кадра.
@Composable
internal fun ArtworkTransition(showText: Boolean, modifier: Modifier, cover: @Composable () -> Unit, text: @Composable () -> Unit) {
    val progress by animateFloatAsState(if (showText) 1f else 0f,
        if (LocalReduceMotion.current) snap() else tween(440, easing = CubicBezierEasing(.3f, .05f, .25f, 1f)),
        label = "Обложка и текст")
    Box(modifier) {
        // Нижний край обложки и верх текста идут друг за другом, без наложения.
        if (progress < 1f) Box(Modifier.fillMaxSize().graphicsLayer {
            val shrink = .48f * progress
            scaleX = 1f - shrink
            scaleY = scaleX
            translationY = -size.height * (progress - shrink / 2f)
            alpha = (1f - progress) * (1f - progress)
        }.testTag("playerArtwork")) { cover() }
        if (showText || progress > 0f) Box(Modifier.fillMaxSize().clip(androidx.compose.ui.graphics.RectangleShape)) {
            Box(Modifier.fillMaxSize().graphicsLayer {
                translationY = (size.height + 12.dp.toPx()) * (1f - progress)
                alpha = playerSmooth(progress)
            }.testTag("playerLyrics")) { text() }
        }
    }
}

/// Высоту задаёт выбранный масштаб шрифта, а не метрики символов конкретного трека.
@Composable
private fun Modifier.playerLineHeight(style: TextStyle) =
    height(with(LocalDensity.current) { style.lineHeight.toDp() })

@Composable
private fun PlayerMetadataLine(text: String, style: TextStyle, color: Color, modifier: Modifier = Modifier) {
    Box(modifier.fillMaxWidth().playerLineHeight(style), contentAlignment = Alignment.CenterStart) {
        if (text.isNotBlank()) key(text) {
            val motion = if (LocalReduceMotion.current) Modifier else Modifier.basicMarquee(iterations = Int.MAX_VALUE, initialDelayMillis = 1600, repeatDelayMillis = 1800, velocity = 22.dp)
            // Обрезаем только при отрисовке: TalkBack получает строку целиком.
            Text(text.replace('\n', ' ').replace('\r', ' '), motion, style = style, color = color,
                softWrap = false, maxLines = 1, overflow = TextOverflow.Ellipsis)
        }
    }
}

@Composable
private fun PlayerTitle(music: Music, modifier: Modifier, openArtist: (Song) -> Unit) {
    val metadata = music.playback.item?.mediaMetadata
    val artist = when {
        music.playback.error -> "Не удалось открыть трек"
        else -> music.current?.artist ?: metadata?.artist?.toString().orEmpty()
    }
    val title = music.current?.title ?: metadata?.title?.toString().orEmpty()
    val type = MaterialTheme.typography
    val colors = MaterialTheme.colorScheme
    Column(modifier.heightIn(min = Metrics.touch)) {
        PlayerMetadataLine(title.ifBlank { "Без названия" }, type.headlineSmall.copy(fontWeight = FontWeight.Bold), colors.onSurface)
        val song = music.current
        val action = if (song != null && song.artist.isNotBlank() && !music.playback.error && !music.playback.buffering)
            Modifier.testTag("playerArtist").clickable(interactionSource = null, indication = null,
                onClickLabel = "К исполнителю") { openArtist(song) } else Modifier
        PlayerMetadataLine(artist, type.bodyLarge, colors.onSurfaceVariant, action)
    }
}

@Composable
private fun PlayerControls(music: Music, player: Player, skip: TrackSkip, lyrics: Boolean, artist: (Song) -> Unit, toggleText: () -> Unit) {
    val state = music.playback
    Column(Modifier.fillMaxWidth().padding(vertical = Metrics.gap), verticalArrangement = Arrangement.spacedBy(Metrics.gap)) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            PlayerTitle(music, Modifier.weight(1f), artist)
            music.current?.let { song ->
                if (state.error && song.source != "local") OpenService(song)
                PlayerTextToggle(lyrics, toggleText)
                LikeButton(music, song)
            }
        }
        Timeline(player, state, knownDuration = music.current?.duration)
        Row(Modifier.fillMaxWidth(), Arrangement.SpaceEvenly, Alignment.CenterVertically) {
            PlainAction(if (state.shuffle) "Отключить перемешивание" else "Перемешать", { player.shuffleModeEnabled = !state.shuffle },
                enabled = player.isCommandAvailable(Player.COMMAND_SET_SHUFFLE_MODE)) {
                PlaybackModeIcon(Icons.Rounded.Shuffle, state.shuffle)
            }
            SkipButton(false, state.previous, skip::previous)
            PlayButton(player, state, large = true)
            SkipButton(true, state.next, skip::next)
            RepeatButton(player, state.repeat)
        }
    }
}

@Composable
private fun NextButton(player: Player, state: Playback) {
    SkipButton(true, state.next) { player.seekToNextMediaItem() }
}

/// Обводка утолщает линии активного режима, не меняя размер и положение кнопки.
@Composable
private fun PlaybackModeIcon(icon: ImageVector, active: Boolean) {
    val image = if (!active) icon else remember(icon) {
        val builder = ImageVector.Builder(icon.name + "Bold", icon.defaultWidth, icon.defaultHeight,
            icon.viewportWidth, icon.viewportHeight)
        for (node in icon.root) {
            if (node is VectorPath) builder.addPath(node.pathData, pathFillType = node.pathFillType,
                fill = node.fill, stroke = node.fill, strokeLineWidth = .9f, strokeLineJoin = StrokeJoin.Round)
        }
        builder.build()
    }
    Icon(image, null, tint = if (active) MaterialTheme.colorScheme.primary else LocalContentColor.current)
}

@Composable
private fun RepeatButton(player: Player, mode: Int) {
    val label = when (mode) {
        Player.REPEAT_MODE_ALL -> "Повтор очереди"
        Player.REPEAT_MODE_ONE -> "Повтор трека"
        else -> "Повтор выключен"
    }
    PlainAction(label, {
        player.repeatMode = when (mode) {
            Player.REPEAT_MODE_OFF -> Player.REPEAT_MODE_ALL
            Player.REPEAT_MODE_ALL -> Player.REPEAT_MODE_ONE
            else -> Player.REPEAT_MODE_OFF
        }
    }, enabled = player.isCommandAvailable(Player.COMMAND_SET_REPEAT_MODE)) {
        PlaybackModeIcon(if (mode == Player.REPEAT_MODE_ONE) Icons.Rounded.RepeatOne else Icons.Rounded.Repeat,
            mode != Player.REPEAT_MODE_OFF)
    }
}

@Composable
internal fun PlayButton(player: Player, state: Playback, large: Boolean) {
    // Начинаем точно с радиуса круга: при большем значении первые кадры обрезались до 38 dp.
    val diameter = if (large) 76.dp else Metrics.touch
    val radius by animateDpAsState(if (state.active && large) 16.dp else diameter / 2,
        if (LocalReduceMotion.current) snap() else tween(460, easing = CubicBezierEasing(.4f, .05f, .25f, 1f)),
        label = "Форма кнопки")
    val input = remember { MutableInteractionSource() }
    val motion = playerButtonMotion(input, primary = true)
    val toggle: () -> Unit = {
        if (state.active) player.pause() else {
            if (player.playbackState == Player.STATE_ENDED) player.seekToDefaultPosition()
            if (player.playbackState == Player.STATE_IDLE) player.prepare()
            player.play()
        }
    }
    val icon: @Composable () -> Unit = {
        if (state.buffering) LoadingMark(Modifier.size(diameter * .7f).semantics {
            contentDescription = if (state.active) "Пауза" else "Играть"
        }, LocalContentColor.current)
        else PlayPauseIcon(state.active, diameter)
    }
    val shape = RoundedCornerShape(radius)
    if (large && android.os.Build.VERSION.SDK_INT >= 33 && liveGlass()) {
        val base = glassMaterial(radius)
        val style = base.copy(tint = MaterialTheme.colorScheme.primary.copy(if (LocalAppearance.current.quiet) 1f else 206f / 255f),
            adaptiveContrast = -base.adaptiveContrast)
        Box(Modifier.size(diameter).then(motion)) {
            Glass(Modifier.matchParentSize(), style)
            FilledIconButton(onClick = toggle, modifier = Modifier.fillMaxSize(), shape = shape, interactionSource = input,
                colors = IconButtonDefaults.filledIconButtonColors(containerColor = Color.Transparent,
                    contentColor = MaterialTheme.colorScheme.onPrimary), content = icon)
        }
    } else FilledIconButton(onClick = toggle, modifier = Modifier.size(diameter).then(motion), shape = shape,
        interactionSource = input, content = icon)
}

/// Не двигаем ползунок за пальцем таймером. При смене mediaId незавершённый жест сбрасывается.
@Composable
private fun Timeline(player: Player, state: Playback, knownDuration: Long? = null) {
    val id = state.item?.mediaId
    var measured by remember(player, id) { mutableLongStateOf(player.duration) }
    val duration = state.trackDuration(knownDuration, measured)
    var position by remember(player, id) { mutableLongStateOf(player.currentPosition) }
    var drag by remember(player, id) { mutableStateOf<Float?>(null) }
    val smooth = !LocalReduceMotion.current
    LaunchedEffect(player, state, smooth) {
        do {
            measured = player.duration
            position = player.currentPosition
            delay(if (smooth) 100 else 350)
        } while (state.active || state.buffering)
    }
    val fraction = drag ?: if (duration > 0) (position.toFloat() / duration).coerceIn(0f, 1f) else 0f
    Column {
            val enabled = duration > 0 && state.seekable
            val input = remember { MutableInteractionSource() }
            Box(Modifier.fillMaxWidth().height(Metrics.touch)) {
                if (LocalGlass.current) GlassTimeline(fraction, enabled, input)
                else PlayerWave(fraction, state.active, enabled, input)
                val slider = remember(id) { SliderState(fraction) }
                slider.value = fraction
                Slider(state = slider, onValueChange = { drag = it }, enabled = enabled, interactionSource = input,
                    modifier = Modifier.alpha(0f).semantics { contentDescription = "Позиция трека" }, onValueChangeFinished = {
                    if (duration > 0 && player.currentMediaItem?.mediaId == id) drag?.let {
                        position = (duration * it).toLong()
                        player.seekTo(position)
                    }
                    drag = null
                })
            }
            val timeStyle = MaterialTheme.typography.labelLarge
            Row(Modifier.fillMaxWidth().playerLineHeight(timeStyle), horizontalArrangement = Arrangement.SpaceBetween) {
                Text(timestamp(drag?.let { (it * duration).toLong() } ?: position), style = timeStyle, maxLines = 1)
                Text(timestamp(duration.takeIf { it > 0 } ?: -1L), style = timeStyle, maxLines = 1)
            }
    }
}
