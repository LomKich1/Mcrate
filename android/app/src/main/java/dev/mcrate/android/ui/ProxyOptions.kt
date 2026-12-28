package dev.mcrate.android

import androidx.compose.foundation.layout.*
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.input.KeyboardType

@OptIn(ExperimentalMaterial3Api::class, ExperimentalMaterial3ExpressiveApi::class)
@Composable
internal fun ProxyRefresh(content: @Composable () -> Unit) {
    val routes = (LocalContext.current.applicationContext as McrateApplication).routes
    val network by routes.state.collectAsState()
    val pull = androidx.compose.material3.pulltorefresh.rememberPullToRefreshState()
    androidx.compose.material3.pulltorefresh.PullToRefreshBox(
        isRefreshing = network.busy, state = pull, enabled = network.mode == RouteMode.Auto && !network.busy,
        onRefresh = { if (network.mode == RouteMode.Auto && !network.busy) routes.refresh() },
        indicator = {
            Box(Modifier.align(androidx.compose.ui.Alignment.TopCenter)) {
                if (LocalReduceMotion.current) {
                    if (network.busy || pull.distanceFraction > 0f) LoadingMark()
                } else androidx.compose.material3.pulltorefresh.PullToRefreshDefaults.LoadingIndicator(pull, network.busy)
            }
        }) { content() }
}

@Composable
internal fun ProxyOptions() {
    val routes = (LocalContext.current.applicationContext as McrateApplication).routes
    val state by routes.state.collectAsState()
    var consent by remember { mutableStateOf(false) }
    var address by remember { mutableStateOf("") }
    var edit by remember { mutableStateOf(false) }
    var selection by remember { mutableStateOf<RouteResult?>(null) }
    fun start() { if (state.mode == RouteMode.Auto) routes.refresh() else consent = true }
    fun label(value: String?): String = when {
        value == null -> "Напрямую"
        value.startsWith("socks5h://") -> "SOCKS5 · ${value.substringAfter("://")}"
        else -> "HTTP · $value"
    }
    val enabled = state.mode != RouteMode.Off
    SettingsGroup("Подключение",
        Setting(Icons.Rounded.VpnLock, "Прокси", if (enabled) state.mode.title else "Выключен", enabled) {
            if (enabled) routes.disable() else start()
        },
        Setting(Icons.Rounded.Cloud, "SoundCloud", label(state.sc)),
        Setting(Icons.Rounded.MusicNote, "YouTube Music", label(state.yt)))
    Column(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(Metrics.inset)) {
        state.message?.let { Text(it, style = MaterialTheme.typography.bodyMedium) }
        if (state.busy) OutlinedButton(routes::cancel, Modifier.fillMaxWidth()) { Text("Отмена") }
        else {
            Button(::start, Modifier.fillMaxWidth()) { Text("Выбрать лучший прокси") }
            FilledTonalButton({ edit = true }, Modifier.fillMaxWidth()) { Text("Добавить прокси") }
        }
    }
    if (state.results.isNotEmpty()) SettingsGroup("Время ответа поиска", *state.results.map { row ->
        val active = row.address.isNotEmpty() && row.address in listOf(state.sc, state.yt)
        val title = if (row.address.isEmpty()) "Напрямую" else "${row.country} · ${label(row.address)}"
        fun ms(value: Long?) = value?.let { "$it мс" } ?: "—"
        Setting(if (active) Icons.Rounded.CheckCircle else Icons.Rounded.Language, title,
            "SoundCloud: ${ms(row.sc)} · YTM: ${ms(row.yt)}", action = if (state.busy || row.sc == null && row.yt == null) null else ({ selection = row }))
    }.toTypedArray())
    Text("Экспериментальная функция. Прокси видит ваш IP и домены сервисов. Вход и синхронизация аккаунта идут напрямую, поиск и воспроизведение в режиме прокси — без авторизации. Доступ к аудио может отличаться от доступа к поиску.", style = MaterialTheme.typography.bodySmall)
    if (consent) AlertDialog(onDismissRequest = { consent = false }, title = { Text("Проверить публичные прокси?") },
        text = { Text("Сначала Mcrate проверит прямое подключение. Если поиск недоступен, приложение проверит адреса из Monosans и Proxifly. Они принадлежат третьим лицам и увидят ваш IP и домены. Проверка TLS останется включённой. В режиме «Авто» список обновляется при запуске.") },
        confirmButton = { Button({ consent = false; routes.refresh() }) { Text("Проверить") } },
        dismissButton = { TextButton({ consent = false }) { Text("Отмена") } })
    if (edit) AlertDialog(onDismissRequest = { edit = false }, title = { Text("Свой прокси") },
        text = { Column {
            OutlinedTextField(address, { address = it.take(80) }, label = { Text("IPv4:порт") }, singleLine = true,
                keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Uri), isError = address.isNotBlank() && publicEndpoint(address) == null)
            Text("HTTP CONNECT или socks5://IPv4:порт, без пароля. Только публичный IP.", style = MaterialTheme.typography.bodySmall)
        } }, confirmButton = { Button({ routes.refresh(address); edit = false; address = "" }, enabled = publicEndpoint(address) != null) { Text("Проверить") } },
        dismissButton = { TextButton({ edit = false }) { Text("Отмена") } })
    selection?.let { row ->
        AlertDialog(onDismissRequest = { selection = null }, title = { Text("Закрепить маршрут") },
            text = { Column {
                Text(label(row.address.ifEmpty { null }))
                for (cloud in listOf(true, false)) if (row.delay(cloud) != null) {
                    FilledTonalButton({ routes.pin(row, cloud); selection = null }, Modifier.fillMaxWidth()) {
                        Text(if (cloud) "SoundCloud" else "YouTube Music")
                    }
                }
            } }, confirmButton = { TextButton({ selection = null }) { Text("Отмена") } })
    }
}
