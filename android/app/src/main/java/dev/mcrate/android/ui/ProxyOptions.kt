package dev.mcrate.android

import android.net.NetworkCapabilities
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.selection.toggleable
import androidx.compose.ui.Alignment
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.unit.dp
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
    val paused by routes.paused.collectAsState()
    val switching by routes.autoSwitch.collectAsState()
    val excluded by routes.excluded.collectAsState()
    val networks = mapOf(NetworkCapabilities.TRANSPORT_VPN to "VPN", NetworkCapabilities.TRANSPORT_CELLULAR to "Мобильная сеть", NetworkCapabilities.TRANSPORT_WIFI to "Wi-Fi")
    var draft by remember { mutableStateOf<Set<Int>?>(null) }
    var edit by remember { mutableStateOf(false) }
    var selection by remember { mutableStateOf<RouteResult?>(null) }
    fun start() { if (state.mode == RouteMode.Auto) routes.refresh() else consent = true }
    fun label(value: String?): String = when {
        value == null -> "Напрямую"
        value.startsWith("socks5h://") -> "SOCKS5 · ${value.substringAfter("://")}"
        else -> "HTTP · $value"
    }
    val enabled = state.mode != RouteMode.Off
    val colors = MaterialTheme.colorScheme
    val group = RoundedCornerShape(22.dp)
    val minutes by routes.minutes.collectAsState()
    val times = mapOf(0 to "Никогда", 15 to "Через 15 минут", 60 to "Через час", 180 to "Через 3 часа", 480 to "Через 8 часов")
    var timer by remember { mutableStateOf(false) }
    Surface(shape = RoundedCornerShape(50), color = if (enabled) colors.primary else colors.surfaceContainerHighest) {
        Row(Modifier.fillMaxWidth().toggleable(enabled, role = Role.Switch, enabled = enabled || !state.busy && !paused) {
            if (enabled) routes.disable() else start()
        }.heightIn(min = 60.dp).padding(horizontal = 20.dp), verticalAlignment = Alignment.CenterVertically) {
            Text("Использовать прокси", Modifier.weight(1f), style = MaterialTheme.typography.titleMedium)
            Switch(enabled, onCheckedChange = null, colors = SwitchDefaults.colors(checkedTrackColor = colors.onPrimary, checkedThumbColor = colors.primary))
        }
    }
    Column {
        Text("Основные", Modifier.padding(start = 12.dp, top = 8.dp, bottom = 8.dp), color = colors.primary, style = MaterialTheme.typography.titleSmall)
        if (state.mode == RouteMode.Auto) {
            Surface(shape = group, color = colors.surfaceContainer) {
                Row(Modifier.fillMaxWidth().toggleable(switching, role = Role.Switch, onValueChange = routes::setAutoSwitch)
                    .heightIn(min = 54.dp).padding(horizontal = 20.dp), verticalAlignment = Alignment.CenterVertically) {
                    Text("Автопереключение прокси", Modifier.weight(1f))
                    Switch(switching, onCheckedChange = null)
                }
            }
            Spacer(Modifier.height(12.dp))
        }
        Surface(shape = group, color = colors.surfaceContainer) {
            Column {
                Row(Modifier.fillMaxWidth().pressAction { draft = excluded }.heightIn(min = 54.dp).padding(horizontal = 20.dp), verticalAlignment = Alignment.CenterVertically) {
                    Text("Отключать прокси", Modifier.weight(1f))
                    Text(when (excluded.size) {
                        0 -> "Никогда"
                        1 -> networks[excluded.first()].orEmpty()
                        else -> "Сетей: ${excluded.size}"
                    }, color = colors.primary)
                }
                if (enabled || minutes != 0) {
                    HorizontalDivider(Modifier.padding(start = 20.dp))
                    Row(Modifier.fillMaxWidth().pressAction { timer = true }.heightIn(min = 54.dp).padding(horizontal = 20.dp), verticalAlignment = Alignment.CenterVertically) {
                        Text("Таймер", Modifier.weight(1f))
                        Text(times[minutes].orEmpty(), color = colors.primary)
                    }
                }
            }
        }
        if (paused) Text("В этой сети прокси отключены", Modifier.padding(12.dp), style = MaterialTheme.typography.bodySmall)
    }
    Column {
        Row(Modifier.fillMaxWidth().padding(start = 12.dp, end = 4.dp), verticalAlignment = Alignment.CenterVertically) {
            Text("Подключения", Modifier.weight(1f), color = colors.primary, style = MaterialTheme.typography.titleSmall)
            TextButton(enabled = !paused, onClick = { if (state.busy) routes.cancel() else start() }) {
                Text(if (state.busy) "Отмена" else "Обновить")
            }
        }
        Surface(shape = group, color = colors.surfaceContainer) {
            Column {
                for (row in state.results) {
                    val active = enabled && !paused && (row.address == state.sc.orEmpty() || row.address == state.yt.orEmpty())
                    val available = row.sc != null || row.yt != null
                    val status = when {
                        state.busy && !active -> "Проверка…"
                        !available -> "Недоступен"
                        active -> "Выбран"
                        else -> "Доступен"
                    }
                    val tint = if (!available) colors.error else if (active) colors.primary else colors.onSurfaceVariant
                    Row(Modifier.fillMaxWidth().heightIn(min = 68.dp).padding(start = 20.dp, end = 8.dp), verticalAlignment = Alignment.CenterVertically) {
                        val name = row.address.substringAfter("://").ifEmpty { "Напрямую" }
                        Column(Modifier.weight(1f).pressAction { selection = row }.padding(vertical = 10.dp)) {
                            Text(name, style = MaterialTheme.typography.bodyLarge)
                            Row(verticalAlignment = Alignment.CenterVertically) {
                                if (active) Icon(Icons.Rounded.Check, null, Modifier.size(16.dp), tint = tint)
                                val time = listOfNotNull(row.sc, row.yt).minOrNull()
                                Text(if (time != null && (!state.busy || active)) "$status · поиск $time мс" else status,
                                    color = tint, style = MaterialTheme.typography.bodyMedium)
                            }
                        }
                        IconButton({ selection = row }) { Icon(Icons.Rounded.Info, "Подробнее: $name", tint = colors.onSurfaceVariant) }
                    }
                    HorizontalDivider(Modifier.padding(start = 20.dp), color = colors.outlineVariant.copy(alpha = .45f))
                }
                Surface(onClick = { edit = true }, enabled = !state.busy && !paused, color = colors.surfaceContainer) {
                    Box(Modifier.fillMaxWidth().heightIn(min = 54.dp).padding(horizontal = 20.dp), contentAlignment = Alignment.CenterStart) {
                        Text("Добавить прокси")
                    }
                }
            }
        }
        state.message?.let { Text(it, Modifier.padding(12.dp), style = MaterialTheme.typography.bodySmall, color = colors.onSurfaceVariant) }
    }
    draft?.let { selected ->
        AlertDialog(onDismissRequest = { draft = null }, title = { Text("Отключать прокси") },
            text = { Column { networks.forEach { (type, title) ->
                val checked = type in selected
                Row(Modifier.fillMaxWidth().toggleable(checked, role = Role.Checkbox) {
                    draft = if (it) selected + type else selected - type
                }.heightIn(min = 48.dp), verticalAlignment = Alignment.CenterVertically) {
                    Icon(if (checked) Icons.Rounded.CheckCircle else Icons.Rounded.RadioButtonUnchecked, null,
                        tint = if (checked) colors.primary else colors.outline)
                    Text(title, Modifier.padding(start = 16.dp))
                }
            } } }, confirmButton = { TextButton({ routes.setExcluded(selected); draft = null }) { Text("ОК") } },
            dismissButton = { TextButton({ draft = null }) { Text("Отмена") } })
    }
    if (timer) AlertDialog(onDismissRequest = { timer = false }, title = { Text("Таймер") },
        text = { Column { times.forEach { (value, title) ->
            Row(Modifier.fillMaxWidth().pressAction { routes.setDuration(value); timer = false }.heightIn(min = 48.dp), verticalAlignment = Alignment.CenterVertically) {
                Text(title, Modifier.weight(1f))
                if (value == minutes) Icon(Icons.Rounded.Check, null, tint = colors.primary)
            }
        } } }, confirmButton = { TextButton({ timer = false }) { Text("Отмена") } })
    if (consent) AlertDialog(onDismissRequest = { consent = false }, title = { Text("Проверить публичные прокси?") },
        text = { Text("Сначала Mcrate проверит прямое подключение. Если поиск недоступен, приложение проверит адреса из Monosans и Proxifly. Они принадлежат третьим лицам и увидят ваш IP и домены. Проверка TLS останется включённой. Вход и синхронизация идут напрямую. Проверяем поиск, а не воспроизведение. В режиме «Авто» список обновляется при запуске.") },
        confirmButton = { Button({ consent = false; routes.refresh() }) { Text("Выбрать лучший прокси") } },
        dismissButton = { TextButton({ consent = false }) { Text("Отмена") } })
    if (edit) {
        var host by remember { mutableStateOf("") }
        var port by remember { mutableStateOf("") }
        var socks by remember { mutableStateOf(true) }
        val endpoint = publicEndpoint((if (socks) "socks5://" else "http://") + "$host:$port")
        AlertDialog(onDismissRequest = { edit = false }, title = { Text("Прокси-сервер") },
            text = { Column {
                for (type in listOf(true, false)) Row(Modifier.fillMaxWidth().pressAction { socks = type }.heightIn(min = 48.dp), verticalAlignment = Alignment.CenterVertically) {
                    Text(if (type) "Прокси SOCKS5" else "HTTP CONNECT", Modifier.weight(1f))
                    RadioButton(socks == type, onClick = null)
                }
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    OutlinedTextField(host, { host = it.trim().take(15) }, Modifier.weight(2f), label = { Text("Сервер") }, singleLine = true,
                        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Uri))
                    OutlinedTextField(port, { port = it.filter(Char::isDigit).take(5) }, Modifier.weight(1f), label = { Text("Порт") }, singleLine = true,
                        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number))
                }
                Text("Публичный IPv4 без авторизации", style = MaterialTheme.typography.bodySmall)
            } }, confirmButton = { Button({ endpoint?.let { routes.refresh(it); edit = false } }, enabled = endpoint != null && !paused) { Text("Проверить") } },
            dismissButton = { TextButton({ edit = false }) { Text("Отмена") } })
    }
    selection?.let { row ->
        AlertDialog(onDismissRequest = { selection = null }, title = { Text("Подключение") },
            text = { Column {
                Text(label(row.address.ifEmpty { null }))
                if (row.address.isNotEmpty()) Text(row.country)
                Text("Время ответа поиска", Modifier.padding(top = 12.dp), color = colors.primary)
                for (cloud in listOf(true, false)) {
                    val service = if (cloud) "SoundCloud" else "YouTube Music"
                    val time = row.delay(cloud)
                    val selected = enabled && row.address == (if (cloud) state.sc else state.yt).orEmpty()
                    Text("$service: ${time?.let { "$it мс" } ?: "—"}")
                    if (time != null) FilledTonalButton({ routes.pin(row, cloud); selection = null }, Modifier.fillMaxWidth(), enabled = !state.busy) {
                        Text(if (selected) "✓ $service" else "Выбрать для $service")
                    }
                }
            } }, confirmButton = { TextButton({ selection = null }) { Text("Отмена") } })
    }
}
