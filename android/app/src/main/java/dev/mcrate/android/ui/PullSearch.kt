package dev.mcrate.android

import androidx.activity.compose.BackHandler
import androidx.compose.animation.core.FastOutSlowInEasing
import androidx.compose.animation.core.animate
import androidx.compose.animation.core.tween
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.input.nestedscroll.*
import androidx.compose.ui.layout.layout
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.unit.Velocity
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.launch
import kotlin.math.roundToInt

/// Доля хода пальца, которую проходит поле при протяжке.
private const val PULL_RESISTANCE = .55f
/// При быстром взмахе направление важнее пройденного расстояния (пиксели в секунду).
private const val SETTLE_VELOCITY = 400f
private const val SETTLE_MS = 220

/// Поле живёт вне списка: прокрутка не пересоздаёт редактор и не сбрасывает курсор.
@Composable
internal fun PullSearch(
    list: LazyListState, padding: PaddingValues, query: String, field: @Composable (Modifier) -> Unit,
    suggestions: @Composable () -> Unit, content: LazyListScope.() -> Unit,
) {
    val focus = LocalFocusManager.current
    val keyboard = LocalSoftwareKeyboardController.current
    val scope = rememberCoroutineScope()
    val reduced = LocalReduceMotion.current
    val pull = remember(scope, keyboard, reduced) { SearchPullConnection(scope, reduced) { keyboard?.hide() } }
    LaunchedEffect(query) { pull.expand() }
    BackHandler(enabled = pull.focused) { focus.clearFocus() }
    // Пока редактор открыт, выдача не должна перекрывать его и подсказки.
    // После сворачивания переносим тот же отступ внутрь списка: строки теперь
    // проходят через рассеивание шапки, не меняя начальную позицию первой строки.
    val collapsed by remember(pull) { derivedStateOf { pull.reveal == 0f } }
    val listPadding = if (collapsed) padding else PaddingValues(bottom = padding.calculateBottomPadding())
    val fieldInset = if (collapsed) Modifier else Modifier.padding(top = padding.calculateTopPadding())
    Column(Modifier.fillMaxSize().then(fieldInset)) {
        Box(Modifier.clipToBounds().layout { measurable, constraints ->
            val placeable = measurable.measure(constraints)
            pull.heightPx = placeable.height.toFloat()
            val visible = (placeable.height * pull.reveal).roundToInt()
            layout(placeable.width, visible) {
                if (visible > 0) placeable.place(0, visible - placeable.height)
            }
        }) {
            field(Modifier.onFocusChanged { pull.focusChanged(it.isFocused) })
        }
        // Нулевая высота скрытой подсказки внутри LazyColumn привязывала список к первому треку.
        // Отдельный слот раскрывается над выдачей без сброса её позиции.
        suggestions()
        LazyColumn(Modifier.weight(1f).fillMaxWidth().nestedScroll(pull), state = list, contentPadding = listPadding, content = content)
    }
}

private class SearchPullConnection(
    private val scope: CoroutineScope, private val reduced: Boolean, private val hideKeyboard: () -> Unit,
) : NestedScrollConnection {
    var heightPx = 0f
    var reveal by mutableFloatStateOf(1f)
        private set
    var focused by mutableStateOf(false)
        private set
    private var settle: Job? = null

    fun focusChanged(value: Boolean) {
        if (focused == value) return
        focused = value
        expand()
    }

    fun expand() {
        settle?.cancel()
        reveal = 1f
    }

    // Вверх сначала уезжает поле. Во время ввода список прокручивается независимо от него.
    override fun onPreScroll(available: Offset, source: NestedScrollSource): Offset {
        if (source != NestedScrollSource.UserInput || available.y == 0f) return Offset.Zero
        if (focused) {
            hideKeyboard()
            return Offset.Zero
        }
        return if (available.y < 0f && reveal > 0f) drag(available.y) else Offset.Zero
    }

    // Вниз берём только остаток жеста, который список не смог прокрутить у верхней границы.
    override fun onPostScroll(consumed: Offset, available: Offset, source: NestedScrollSource): Offset {
        if (focused || source != NestedScrollSource.UserInput || available.y <= 0f || reveal >= 1f) return Offset.Zero
        return drag(available.y)
    }

    private fun drag(dy: Float): Offset {
        if (heightPx <= 0f) return Offset.Zero
        settle?.cancel()
        val travel = heightPx / PULL_RESISTANCE
        val previous = reveal
        reveal = (previous + dy / travel).coerceIn(0f, 1f)
        return Offset(0f, (reveal - previous) * travel)
    }

    override suspend fun onPreFling(available: Velocity): Velocity {
        if (focused || reveal <= 0f || reveal >= 1f) return Velocity.Zero
        val target = when {
            available.y > SETTLE_VELOCITY -> 1f
            available.y < -SETTLE_VELOCITY -> 0f
            reveal >= .5f -> 1f
            else -> 0f
        }
        settle?.cancel()
        if (reduced) reveal = target
        else settle = scope.launch {
            animate(reveal, target, animationSpec = tween(SETTLE_MS, easing = FastOutSlowInEasing)) { value, _ ->
                reveal = value
            }
        }
        return Velocity.Zero
    }
}
