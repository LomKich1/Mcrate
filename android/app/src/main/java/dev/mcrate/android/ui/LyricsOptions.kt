package dev.mcrate.android

import androidx.compose.foundation.layout.*
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext

@Composable
internal fun LyricsOptions(a: Appearance, change: Change) {
    val models = (LocalContext.current.applicationContext as McrateApplication).speechModels
    Choices("Источник текста", LyricsSource.entries.map { it.title }, a.lyricsSource.ordinal) {
        change(a.copy(lyricsSource = LyricsSource.entries[it]))
    }
    SettingsGroup("Отображение", Setting(Icons.Rounded.Lyrics, "Выделять слова в строках", "При наличии меток слов", a.wordLyrics) {
        change(a.copy(wordLyrics = !a.wordLyrics))
    })
    if (a.lyricsSource != LyricsSource.Services) {
        SettingsGroup("Распознавание", Setting(Icons.Rounded.AutoAwesome, "Запускать при открытии текста",
            "Только пока открыт плеер", a.autoLyrics) { change(a.copy(autoLyrics = !a.autoLyrics)) })
    }
    Choices("Whisper · на устройстве", SpeechModel.entries.map { it.title }, a.speechModel.ordinal) {
        change(a.copy(speechModel = SpeechModel.entries[it]))
    }
    val model = a.speechModel
    val busy = models.current
    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
        val label = if (busy != null) "${busy.title} · ${models.progress}%" else "${model.title} · ${model.bytes / 1000000} МБ"
        Text(label, Modifier.weight(1f))
        when {
            busy != null -> PressTextButton(models::cancel) { Text("Отмена") }
            model in models.ready -> PressTextButton({ models.remove(model) }) { Text("Удалить модель") }
            else -> PressButton({ models.download(model) }) { Text("Скачать модель") }
        }
    }
    if (busy != null) LinearProgressIndicator({ models.progress / 100f }, Modifier.fillMaxWidth())
    models.error?.let { Text(it, color = MaterialTheme.colorScheme.error) }
    LyricsCacheOptions()
}
