package dev.mcrate.android

import android.app.Activity
import androidx.activity.compose.BackHandler
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.CubicBezierEasing
import androidx.compose.animation.core.FastOutLinearInEasing
import androidx.compose.animation.core.spring
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.input.pointer.util.VelocityTracker
import androidx.compose.ui.platform.*
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.dp
import androidx.core.view.WindowCompat
import kotlin.math.abs
import kotlin.math.pow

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
    val view = LocalView.current
    val density = LocalDensity.current
    val colors = remember(appearance.palette, appearance.accent, appearance.customDark, appearance.glass) {
        when (appearance.palette) {
            Palette.Dark -> dark
            Palette.Light -> light
            Palette.Mono -> mono
            else -> appearance.desktopScheme()
        }
    }
    SideEffect {
        (context as? Activity)?.window?.let { window ->
            val bars = WindowCompat.getInsetsController(window, view)
            bars.isAppearanceLightStatusBars = appearance.light
            bars.isAppearanceLightNavigationBars = appearance.light
        }
    }
    CompositionLocalProvider(LocalAppearance provides appearance, LocalGlass provides appearance.glass,
        LocalReduceMotion provides !appearance.animations,
        LocalDensity provides Density(density.density, density.fontScale * appearance.text.factor)) {
        MaterialExpressiveTheme(colorScheme = colors, typography = mcrateType) {
            Surface(Modifier.fillMaxSize()) {
                val focus = LocalFocusManager.current
                SettingsHost(underlay = { open ->
                    content { focus.clearFocus(); open() }
                }) { updated ->
                    appearance = updated
                    preferences.save(updated)
                }
            }
        }
    }
}

/// Параметры перехода Files → Groups из ScreenPush в ScheduleApp.
private const val OpenMs = 300
private const val CloseMs = 220
private val OpenEasing = CubicBezierEasing(.20f, .40f, .30f, 1f)
private const val Parallax = .30f
private const val UnderlayScale = .92f
private const val DimMax = .85f
private val PushRadius = 32.dp
private const val DismissFraction = .35f
private const val FlickVelocity = 800f

/// Сохраняем только открытый раздел: после поворота не повторяем анимацию входа.
@Composable
internal fun <T : Any> SettingsPush(
    parallax: Boolean = true, backEnabled: Boolean = true, transition: SettingsMotion? = null,
    underlay: @Composable (open: (T) -> Unit) -> Unit,
    screen: @Composable (T, close: () -> Unit) -> Unit,
) {
    // В маршруте медиатеки могут быть сотни треков — не кладём их в Bundle.
    var destination by if (parallax) rememberSaveable { mutableStateOf<T?>(null) }
        else remember { mutableStateOf<T?>(null) }
    var visible by remember { mutableStateOf(destination) }
    val reduced = LocalReduceMotion.current
    val motion = transition ?: remember { SettingsMotion(visible != null) }
    val open = destination != null
    val close = { destination = null }
    LaunchedEffect(open, reduced, motion.dragging) {
        if (!motion.dragging || !open) {
            motion.settle(open, reduced)
            if (!open) visible = null
        }
    }
    Box(Modifier.fillMaxSize()) {
        val page = visible
        val semantics = if (page != null) Modifier.clearAndSetSemantics {} else Modifier
        val transform = if (!parallax) Modifier else Modifier.graphicsLayer {
            val shown = motion.shown
            scaleX = 1f - (1f - UnderlayScale) * shown
            scaleY = scaleX
            translationX = -Parallax * size.width * shown
        }
        Box(Modifier.fillMaxSize().then(transform).then(semantics)) {
            underlay { next ->
                if (visible == null) {
                    visible = next
                    destination = next
                }
            }
        }
        if (page != null) {
            BackHandler(enabled = backEnabled, onBack = close)
            Box(Modifier.fillMaxSize().graphicsLayer { alpha = DimMax * motion.shown.pow(.65f) }
                .background(Color.Black).pointerInput(Unit) { awaitPointerEventScope { while (true) awaitPointerEvent() } })
            Box(Modifier.fillMaxSize().swipeBack(motion, open && backEnabled, close).graphicsLayer {
                val shown = motion.shown
                translationX = size.width * (1f - shown)
                val radius = PushRadius.toPx() * ((1f - shown) * 4f).coerceIn(0f, 1f)
                clip = radius > .5f
                if (clip) shape = RoundedCornerShape(radius)
            }) { screen(page, close) }
        }
    }
}

/// Одно положение управляет обоими слоями, поэтому при отмене жеста затемнение не скачет.
internal class SettingsMotion(restored: Boolean) {
    private val progress = Animatable(if (restored) 1f else 0f).apply { updateBounds(0f, 1f) }
    private var releaseVelocity: Float? = null
    private var drag by mutableFloatStateOf(0f)
    var dragging by mutableStateOf(false)
    val shown get() = (progress.value - drag).coerceIn(0f, 1f)

    fun move(distance: Float) {
        dragging = true
        drag = distance.coerceIn(0f, 1f)
    }

    fun release(velocityX: Float, width: Int): Boolean {
        // При движении вправо видимая доля страницы уменьшается.
        releaseVelocity = -velocityX / width.coerceAtLeast(1)
        return 1f - shown > DismissFraction || velocityX > FlickVelocity
    }

    suspend fun settle(open: Boolean, reduced: Boolean) {
        val current = shown
        val target = if (open) 1f else 0f
        val velocity = releaseVelocity
        releaseVelocity = null
        progress.snapTo(current)
        drag = 0f
        when {
            reduced || current == target -> progress.snapTo(target)
            velocity != null || (open && current > 0f) -> progress.animateTo(
                target, spring(dampingRatio = 1f, stiffness = 632f, visibilityThreshold = .0005f),
                initialVelocity = velocity ?: 0f,
            )
            open -> progress.animateTo(target, tween((OpenMs * (1f - current)).toInt().coerceAtLeast(120), easing = OpenEasing))
            else -> progress.animateTo(target, tween((CloseMs * current).toInt().coerceAtLeast(100), easing = FastOutLinearInEasing))
        }
    }
}

/// Слушаем после дочерних элементов: слайдер и вертикальная прокрутка получают жест первыми.
private fun Modifier.swipeBack(motion: SettingsMotion, open: Boolean, close: () -> Unit) = pointerInput(motion, open) {
    if (!open) return@pointerInput
    awaitEachGesture {
        val down = awaitFirstDown(requireUnconsumed = false)
        if (motion.shown != 1f || size.width == 0) return@awaitEachGesture
        val velocity = VelocityTracker()
        velocity.addPosition(down.uptimeMillis, down.position)
        val slop = viewConfiguration.touchSlop
        try {
            while (true) {
                val change = awaitPointerEvent().changes.singleOrNull() ?: break
                if (change.id != down.id || change.isConsumed) break
                val delta = change.position - down.position
                velocity.addPosition(change.uptimeMillis, change.position)
                if (!change.pressed) {
                    if (motion.dragging && motion.release(velocity.calculateVelocity().x, size.width)) close()
                    break
                }
                if (!motion.dragging) {
                    if (abs(delta.x) <= slop && abs(delta.y) <= slop) continue
                    if (delta.x <= abs(delta.y)) break
                }
                change.consume()
                motion.move((delta.x - slop) / size.width)
            }
        } finally {
            motion.dragging = false
        }
    }
}
