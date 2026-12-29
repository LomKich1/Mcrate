package dev.mcrate.android

import androidx.compose.foundation.layout.*
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.TextObfuscationMode
import androidx.compose.foundation.text.input.clearText
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.rounded.Logout
import androidx.compose.material.icons.rounded.Cloud
import androidx.compose.material.icons.rounded.DeleteOutline
import androidx.compose.material.icons.rounded.Refresh
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.DialogProperties
import androidx.compose.ui.window.SecureFlagPolicy

@Composable
internal fun SoundCloudOptions(session: SoundCloudSession) {
    val state by session.state.collectAsState()
    var entering by remember { mutableStateOf(false) }
    var confirm by remember { mutableStateOf(false) }
    val profile = state.profile
    Column(verticalArrangement = Arrangement.spacedBy(Metrics.inset)) {
        SectionTitle("SoundCloud")
        when {
            state.busy -> LoadingRow()
            profile != null -> {
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Metrics.gap)) {
                    Cover(profile.avatar, Modifier.size(56.dp), 28.dp)
                    Column(Modifier.weight(1f)) {
                        Text(profile.name, style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.Bold)
                        Text("Лайки сохраняются в «Любимых» на устройстве. Изменения в Mcrate не отправляются в SoundCloud.", style = MaterialTheme.typography.bodyMedium)
                    }
                    PlainAction("Выйти из SoundCloud", { confirm = true }) { Icon(Icons.AutoMirrored.Rounded.Logout, null) }
                }
            }
            state.saved -> Row {
                TextButton(onClick = session::restore) { Icon(Icons.Rounded.Refresh, null); Text("Повторить") }
                TextButton(onClick = session::logout) { Icon(Icons.Rounded.DeleteOutline, null); Text("Удалить токен") }
            }
            else -> {
                FilledTonalButton(onClick = { entering = true }, modifier = Modifier.fillMaxWidth()) {
                    Icon(Icons.Rounded.Cloud, null)
                    Spacer(Modifier.width(Metrics.inset))
                    Text("Войти по OAuth-токену")
                }
                Text("Неофициальный вход, как в Mcrate для ПК. Используйте только свой токен.",
                    style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
        }
        state.message?.let { Text(it, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.error) }
    }
    if (entering) TokenDialog({ entering = false }, submit = session::login)
    if (confirm) AlertDialog(onDismissRequest = { confirm = false }, title = { Text("Выйти из SoundCloud?") },
        text = { Text("Токен и кэш аккаунта будут удалены. Импортированные лайки останутся в «Любимых» на устройстве.") },
        confirmButton = { TextButton(onClick = { confirm = false; session.logout() }) { Text("Выйти") } },
        dismissButton = { TextButton(onClick = { confirm = false }) { Text("Отмена") } })
}

/// Не используем rememberSaveable: содержимое поля не должно попадать в Bundle при повороте экрана.
@Composable
internal fun TokenDialog(close: () -> Unit, importService: String? = null, submit: (String) -> Unit) {
    val field = remember { TextFieldState() }
    DisposableEffect(field) { onDispose { field.clearText() } }
    val valid = field.text.isNotBlank() && field.text.length <= 2054
    fun accept() {
        if (!valid) return
        val value = field.text.toString()
        field.clearText()
        close()
        submit(value)
    }
    AlertDialog(onDismissRequest = close, properties = DialogProperties(securePolicy = SecureFlagPolicy.SecureOn),
        title = { Text(if (importService == null) "Вход в SoundCloud" else "Импорт · $importService") }, text = {
            Column(verticalArrangement = Arrangement.spacedBy(Metrics.gap)) {
                Text("Токен даёт доступ к аккаунту. Введите только его значение, без cookies. Не отправляйте его другим людям.")
                OutlinedSecureTextField(state = field, modifier = Modifier.fillMaxWidth().testTag("cloudToken"),
                    textObfuscationMode = TextObfuscationMode.Hidden, label = { Text("OAuth-токен") },
                    isError = field.text.isNotBlank() && !valid, onKeyboardAction = { accept() })
                Text(if (importService == null) "Mcrate сохранит токен в зашифрованном виде и добавит лайки в локальные «Любимые». Они останутся после выхода."
                    else "Токен будет отправлен только в $importService для чтения списка и не сохранится на устройстве.",
                    style = MaterialTheme.typography.bodySmall)
            }
        }, confirmButton = { TextButton(enabled = valid, onClick = ::accept) { Text(if (importService == null) "Войти" else "Продолжить") } },
        dismissButton = { TextButton(onClick = close) { Text("Отмена") } })
}
