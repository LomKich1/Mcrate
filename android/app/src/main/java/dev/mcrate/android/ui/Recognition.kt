package dev.mcrate.android

import androidx.compose.foundation.layout.*
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalWindowInfo
import androidx.compose.ui.unit.dp
import androidx.media3.common.Player
import kotlinx.coroutines.*
import uniffi.mcrate_ffi.SongText

@Composable
internal fun RecognizedText(app: McrateApplication, song: Song, player: Player, reference: SongText?, active: Boolean) {
    val prefs = LocalAppearance.current
    val model = prefs.speechModel
    val visible = active && LocalWindowInfo.current.isWindowFocused
    val transcript = remember(model, song.id) { Transcript(app, song, model) }
    var data by remember(transcript) { mutableStateOf<SongText?>(null) }
    var message by remember(transcript) { mutableStateOf<String?>(null) }
    var busy by remember(transcript) { mutableStateOf(false) }
    var attempt by remember(transcript) { mutableIntStateOf(0) }
    var seconds by remember(transcript) { mutableIntStateOf(0) }
    val ready = model in app.speechModels.ready
    LaunchedEffect(transcript, visible, attempt, ready) {
        if (!visible || data != null) return@LaunchedEffect
        try {
            var words = transcript.read()
            if (words == null) {
                if (!ready) { message = "Скачайте ${model.title} в настройках «Текст и нейросети»"; return@LaunchedEffect }
                if (attempt == 0 && !prefs.autoLyrics) return@LaunchedEffect
                message = null
                busy = true
                seconds = 0
                words = app.recognizeWhenReady(song, model) { seconds = it }
                if (words.isEmpty()) { message = "Не удалось разобрать слова"; return@LaunchedEffect }
                transcript.save(words)
            }
            data = withContext(Dispatchers.Default) {
                if (reference == null) transcript.text(words) else alignLyrics(reference, words)
            }
            // Сохраняем исходную разметку при несовпадении версии трека, не запускаем тот же кеш по кругу.
            if (data == null && reference != null) {
                data = reference
                message = "Показан исходный текст без новых меток"
            }
        } catch (e: CancellationException) { throw e }
        catch (_: Exception) { message = "Ошибка распознавания. Проверьте файл и модель." }
        finally { busy = false }
    }
    Column(Modifier.fillMaxSize(), horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.Center) {
        if (data === reference && data != null) message?.let { Text(it, style = androidx.compose.material3.MaterialTheme.typography.labelMedium) }
        if (data == null) {
            if (busy) Text(if (seconds < 0) "Ожидаем полный трек в кеше…" else "Whisper ${model.title} · ${seconds} с")
            else {
                message?.let { Text(it) }
                if (ready) PressTextButton({ attempt++ }) { Text(if (reference == null) "Распознать на телефоне" else "Синхронизировать текст") }
            }
        }
        val shown = data ?: reference
        if (shown != null) Box(Modifier.weight(1f).padding(top = 4.dp)) {
            if (shown.lines.first().timeMs < 0) PlainLyrics(shown) else LyricLines(shown, player)
        }
    }
}

private suspend fun McrateApplication.recognizeWhenReady(song: Song, model: SpeechModel, progress: (Int) -> Unit): List<uniffi.mcrate_ffi.WordInfo> {
    while (true) {
        try { return Whisper.run(this, song, model, progress) }
        catch (_: IncompleteAudio) { progress(-1); delay(5000) }
    }
}
