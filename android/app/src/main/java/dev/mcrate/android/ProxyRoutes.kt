package dev.mcrate.android

import android.content.Context
import android.net.ConnectivityManager
import android.net.Network
import android.net.NetworkCapabilities
import android.os.SystemClock
import kotlinx.coroutines.*
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.asStateFlow
import org.json.JSONArray
import uniffi.mcrate_ffi.OnlineCatalog
import java.io.IOException
import java.net.*
import javax.net.ssl.HttpsURLConnection

internal enum class RouteMode(val title: String) { Off("Выкл."), Auto("Авто"), Manual("Вручную") }
internal data class RouteResult(val address: String, val country: String, val sc: Long?, val yt: Long?) {
    fun delay(cloud: Boolean) = if (cloud) sc else yt
}
internal data class NetworkState(
    val mode: RouteMode = RouteMode.Off, val sc: String? = null, val yt: String? = null,
    val results: List<RouteResult> = emptyList(), val busy: Boolean = false, val message: String? = null,
)

internal fun List<RouteResult>.bestProxy(cloud: Boolean) = asSequence()
    .filter { it.address.isNotEmpty() && it.delay(cloud) != null }
    .minByOrNull { it.delay(cloud)!! }?.address

internal fun List<RouteResult>.savedRoutes(manualSc: String?, manualYt: String?): NetworkState? {
    fun preferred(address: String?, cloud: Boolean) = address?.takeIf { id ->
        id.isNotEmpty() && any { it.address == id && it.delay(cloud) != null }
    }
    val sc = preferred(manualSc, true)
    val yt = preferred(manualYt, false)
    val mode = if (sc != null || yt != null) RouteMode.Manual else RouteMode.Auto
    return NetworkState(mode, sc ?: bestProxy(true), yt ?: bestProxy(false), this)
        .takeIf { it.sc != null || it.yt != null }
}

internal suspend fun NetworkState.recheckSaved(check: suspend (RouteResult) -> RouteResult): NetworkState {
    val rows = results.chunked(4).flatMap { batch ->
        coroutineScope {
            batch.map { row -> async {
                if (row.address.isEmpty()) row else check(row)
            } }.awaitAll()
        }
    }
    return copy(results = rows, busy = false, message = null)
}

// Не резолвим имена из чужих списков. Запрещены локальные, служебные и неоднозначные IPv4.
internal fun publicEndpoint(raw: String): String? {
    val text = raw.trim()
    val socks = text.startsWith("socks5://") || text.startsWith("socks5h://")
    val value = if (socks) text.substringAfter("://") else text.removePrefix("http://")
    val host = value.substringBefore(':')
    val port = value.substringAfter(':', "").toIntOrNull() ?: return null
    val parts = host.split('.').map { it.toIntOrNull() ?: return null }
    if (parts.size != 4 || parts.any { it !in 0..255 } || port !in 1..65535 || value != "${parts.joinToString(".")}:$port") return null
    val (a, b, c) = parts
    if (a in listOf(0, 10, 127) || a >= 224 || a == 100 && b in 64..127 || a == 169 && b == 254 ||
        a == 172 && b in 16..31 || a == 192 && (b == 168 || b == 0 || b == 88 && c == 99) ||
        a == 198 && (b in 18..19 || b == 51 && c == 100) || a == 203 && b == 0 && c == 113) return null
    return if (socks) "socks5h://$value" else value
}

internal fun routeFor(host: String, state: NetworkState): String? {
    fun domain(value: String) = host == value || host.endsWith(".$value")
    if (state.mode == RouteMode.Off) return null
    return when {
        domain("sndcdn.com") || domain("soundcloud.com") -> state.sc
        domain("googlevideo.com") || domain("ytimg.com") || domain("youtube.com") || host == "lh3.googleusercontent.com" || host == "yt3.googleusercontent.com" || host == "yt3.ggpht.com" -> state.yt
        else -> null
    }
}

private fun downloadList(url: String): String {
    val connection = URL(url).openConnection(Proxy.NO_PROXY) as HttpsURLConnection
    return try {
        connection.connectTimeout = 5000
        connection.readTimeout = 6000
        connection.instanceFollowRedirects = false
        require(connection.responseCode == 200)
        connection.inputStream.bufferedReader().use { input ->
            val data = StringBuilder()
            val buffer = CharArray(8192)
            while (true) {
                val size = input.read(buffer)
                if (size < 0) break
                require(data.length + size <= 6_000_000)
                data.append(buffer, 0, size)
            }
            data.toString()
        }
    } finally { connection.disconnect() }
}

private fun candidates(): Map<String, String> {
    val found = linkedMapOf<String, String>()
    val countries = mutableSetOf<String>()
    val other = mutableMapOf<String, String>()
    runCatching {
        val rows = JSONArray(downloadList("https://raw.githubusercontent.com/monosans/proxy-list/main/proxies.json"))
        for (i in 0 until rows.length()) {
            val row = rows.optJSONObject(i) ?: continue
            val protocol = row.optString("protocol")
            if (protocol !in listOf("http", "socks5") || !row.isNull("username")) continue
            val key = publicEndpoint("$protocol://${row.optString("host")}:${row.optInt("port")}") ?: continue
            val country = row.optJSONObject("geolocation")?.optJSONObject("country")?.optString("iso_code") ?: continue
            if (country !in listOf("US", "NL", "DE", "PL", "GB", "FR", "SE", "FI", "CA", "AT", "CZ", "IT", "ES", "CH", "RO", "HU", "BG", "TR", "JP", "KR")) continue
            if (countries.add("$protocol:$country")) found[key] = country else other[key] = country
        }
    }
    val fallback = runCatching {
        downloadList("https://cdn.jsdelivr.net/gh/proxifly/free-proxy-list@main/proxies/protocols/http/data.txt")
            .lineSequence().mapNotNull(::publicEndpoint).toList().shuffled().take(4)
    }.getOrDefault(emptyList())
    val (socks, web) = found.entries.partition { it.key.startsWith("socks5h://") }
    val sample = socks.shuffled().take(9) + web.shuffled().take(3) + other.entries.shuffled().take(2)
    return sample.associate { it.toPair() } + fallback.associateWith { "HTTP" }
}

internal class ProxyRoutes(
    private val context: Context, private val scope: CoroutineScope,
    private val prefs: android.content.SharedPreferences = context.getSharedPreferences("proxy-routes", Context.MODE_PRIVATE),
) {
    private val mode = RouteMode.entries.find { it.name == prefs.getString("mode", null) } ?: RouteMode.Off
    private fun saved(key: String) = prefs.getString(key, null)?.let(::publicEndpoint)
    private val current = MutableStateFlow(NetworkState(mode, saved("sc"), saved("yt"), readResults()))
    val state = current.asStateFlow()
    private var work: Job? = null
    private val connectivity = context.getSystemService(ConnectivityManager::class.java)
    private val exclusions = MutableStateFlow(prefs.getStringSet("exclude", emptySet()).orEmpty().mapNotNull { it.toIntOrNull() }.toSet())
    val excluded = exclusions.asStateFlow()
    private val vpn = MutableStateFlow(false)
    val vpnActive = vpn.asStateFlow()
    private val bypass = MutableStateFlow(false)
    val paused = bypass.asStateFlow()
    private val switching = MutableStateFlow(prefs.getBoolean("switching", true))
    val autoSwitch = switching.asStateFlow()

    fun setAutoSwitch(value: Boolean) {
        prefs.edit().putBoolean("switching", value).apply()
        switching.value = value
    }

    fun setExcluded(types: Set<Int>) {
        prefs.edit().putStringSet("exclude", types.map { it.toString() }.toSet()).apply()
        exclusions.value = types
        updateNetwork()
    }

    private fun updateNetwork() {
        val caps = connectivity?.getNetworkCapabilities(connectivity.activeNetwork)
        vpn.value = caps?.hasTransport(NetworkCapabilities.TRANSPORT_VPN) == true
        bypass.value = caps != null && exclusions.value.any { caps.hasTransport(it) }
        if (bypass.value && state.value.busy) cancel()
    }

    private var timer: Job? = null
    private val duration = MutableStateFlow(prefs.getInt("minutes", 0))
    val minutes = duration.asStateFlow()

    fun setDuration(value: Int) {
        duration.value = value
        prefs.edit().putInt("minutes", value).apply()
        schedule(state.value.mode != RouteMode.Off)
    }

    private fun schedule(enabled: Boolean, savedDeadline: Long = 0) {
        timer?.cancel()
        val until = when {
            !enabled || minutes.value <= 0 -> 0L
            savedDeadline > 0 -> savedDeadline
            else -> System.currentTimeMillis() + minutes.value * 60000L
        }
        prefs.edit().putLong("until", until).apply()
        if (until > 0) timer = scope.launch {
            delay((until - System.currentTimeMillis()).coerceAtLeast(0L))
            disable()
        }
    }
    private var guest: OnlineCatalog? = null
    private var pair: Pair<String?, String?>? = null
    private val direct by lazy { OnlineCatalog.open(context.cacheDir.absolutePath) }

    @Synchronized fun clearLyricsCache() {
        direct.clearLyricsCache()
        guest?.clearLyricsCache()
    }

    @Synchronized fun catalog(): OnlineCatalog {
        val s = state.value
        if (paused.value || s.mode == RouteMode.Off || s.sc == null && s.yt == null) {
            guest = null
            pair = null
            return direct
        }
        val routes = s.sc to s.yt
        if (pair != routes) {
            guest = OnlineCatalog.routed(context.cacheDir.absolutePath, s.sc, s.yt)
            pair = routes
        }
        return checkNotNull(guest)
    }

    fun install() {
        updateNetwork()
        connectivity?.registerDefaultNetworkCallback(object : ConnectivityManager.NetworkCallback() {
            override fun onCapabilitiesChanged(network: Network, caps: NetworkCapabilities) {
                scope.launch { updateNetwork() }
            }
            override fun onLost(network: Network) { scope.launch { updateNetwork() } }
        })
        val original = ProxySelector.getDefault()
        ProxySelector.setDefault(object : ProxySelector() {
            override fun select(uri: URI): List<Proxy> {
                val address = if (!paused.value && uri.scheme == "https") routeFor(uri.host.orEmpty().lowercase(), state.value) else null
                if (address == null) return original?.select(uri) ?: listOf(Proxy.NO_PROXY)
                val endpoint = address.removePrefix("socks5h://")
                val type = if (endpoint == address) Proxy.Type.HTTP else Proxy.Type.SOCKS
                return listOf(Proxy(type, InetSocketAddress(endpoint.substringBefore(':'), endpoint.substringAfter(':').toInt())))
            }
            override fun connectFailed(uri: URI, sa: SocketAddress, ioe: IOException) {
                if (routeFor(uri.host.orEmpty(), state.value) == null) original?.connectFailed(uri, sa, ioe)
            }
        })
        schedule(mode != RouteMode.Off, prefs.getLong("until", 0))

    }

    private fun readResults(): List<RouteResult> = runCatching {
        val rows = JSONArray(prefs.getString("pool", "[]"))
        List(rows.length()) { rows.getJSONArray(it) }.mapNotNull { row ->
            val id = row.getString(0)
            if (id.isNotEmpty() && publicEndpoint(id) == null) null else
                RouteResult(id, row.getString(1), row.optLong(2).takeIf { it > 0 }, row.optLong(3).takeIf { it > 0 })
        }
    }.getOrDefault(emptyList())

    @Synchronized private fun publish(next: NetworkState) {
        val previous = current.value
        val wasOff = previous.mode == RouteMode.Off
        current.value = next
        if (wasOff != (next.mode == RouteMode.Off)) schedule(wasOff)
        val pool = JSONArray()
        next.results.forEach { pool.put(JSONArray().put(it.address).put(it.country).put(it.sc ?: 0L).put(it.yt ?: 0L)) }
        val edit = prefs.edit()
        if (!wasOff && next.mode == RouteMode.Off) {
            edit.putString("lastMode", previous.mode.name)
                .putString("lastSc", previous.sc).putString("lastYt", previous.yt)
        }
        edit.putString("mode", next.mode.name).putString("sc", next.sc).putString("yt", next.yt)
            .putString("pool", pool.toString()).apply()
        if (next.mode == RouteMode.Off) { guest = null; pair = null }
    }

    fun cancel() {
        work?.cancel()
        current.value = state.value.copy(busy = false, message = null)
    }

    @Synchronized fun enableSaved() {
        val s = state.value
        if (paused.value || s.busy || s.mode != RouteMode.Off) return
        val last = prefs.getString("lastMode", null)
        val sc = saved(if (last == null) "manualSc" else "lastSc")
        val yt = saved(if (last == null) "manualYt" else "lastYt")
        val restored = s.results.savedRoutes(sc, yt) ?: return
        publish(when (last) {
            RouteMode.Auto.name -> restored.copy(mode = RouteMode.Auto)
            RouteMode.Manual.name -> restored.copy(
                sc = restored.sc.takeIf { sc != null }, yt = restored.yt.takeIf { yt != null })
            else -> restored
        })
    }

    @Synchronized fun disable() {
        cancel()
        publish(NetworkState(results = state.value.results))
    }

    @Synchronized fun pin(row: RouteResult, cloud: Boolean? = null) {
        val s = state.value
        if (paused.value || s.busy || row !in s.results) return
        val useSc = cloud != false && row.sc != null
        val useYt = cloud != true && row.yt != null
        if (!useSc && !useYt) return
        val address = row.address.ifEmpty { null }
        publish(s.copy(mode = RouteMode.Manual, message = null,
            sc = if (useSc) address else s.sc, yt = if (useYt) address else s.yt))
    }

    @Synchronized fun rotate(cloud: Boolean, failed: String?): Boolean {
        val s = state.value
        if (paused.value || !switching.value || s.mode != RouteMode.Auto || s.busy) return false
        if (failed != (if (cloud) s.sc else s.yt)) return true
        val backup = s.results.filter { it.address.isNotEmpty() && it.address != failed && it.delay(cloud) != null }
            .minByOrNull { it.delay(cloud)!! } ?: return false
        val pool = s.results.map { if (it.address != failed) it else if (cloud) it.copy(sc = null) else it.copy(yt = null) }
        publish(s.copy(sc = if (cloud) backup.address else s.sc, yt = if (cloud) s.yt else backup.address, results = pool))
        return true
    }

    private fun probe(address: String, country: String, sc: Boolean, yt: Boolean): RouteResult {
        val endpoint = address.ifEmpty { null }
        val catalog = OnlineCatalog.routed(context.cacheDir.absolutePath, endpoint, endpoint)
        fun time(cloud: Boolean): Long? {
            val start = SystemClock.elapsedRealtime()
            return if (catalog.probeService(cloud)) SystemClock.elapsedRealtime() - start else null
        }
        return try { RouteResult(address, country, if (sc) time(true) else null, if (yt) time(false) else null) }
        finally { catalog.close() }
    }

    @Synchronized fun recheck() {
        val old = state.value
        if (paused.value || old.busy || old.results.none { it.address.isNotEmpty() }) return
        current.value = old.copy(busy = true, message = null)
        work = scope.launch {
            val updated = old.recheckSaved { row ->
                withContext(Dispatchers.IO) {
                    try { probe(row.address, row.country, true, true) }
                    catch (e: CancellationException) { throw e }
                    catch (_: Exception) { row.copy(sc = null, yt = null) }
                }
            }
            ensureActive()
            publish(updated)
        }
    }

    @Synchronized fun refresh(manual: String? = null) {
        if (paused.value || current.value.busy || manual != null && publicEndpoint(manual) == null) return
        cancel()
        val old = state.value
        current.value = old.copy(busy = true, message = "Проверяем доступ к каталогам…")
        work = scope.launch {
            try {
                if (manual != null) {
                    val row = withContext(Dispatchers.IO) { probe(checkNotNull(publicEndpoint(manual)), "Свой", true, true) }
                    val pool = (listOf(row) + old.results.filterNot { it.address == row.address }).take(24)
                    publish(old.copy(results = pool, message = if (row.sc == null && row.yt == null) "Нет ответа от обоих сервисов" else "Выберите сервис для закрепления"))
                    return@launch
                }
                val scCheck = async(Dispatchers.IO) { probe("", "Напрямую", true, false) }
                val ytCheck = async(Dispatchers.IO) { probe("", "Напрямую", false, true) }
                val direct = scCheck.await().copy(yt = ytCheck.await().yt)
                val pool = mutableListOf(direct)
                val ownRoutes = old.results.filter { it.country == "Свой" }
                fun best(cloud: Boolean) = (pool + ownRoutes).bestProxy(cloud)
                coroutineScope {
                    val cached = old.results.filter { it.address.isNotEmpty() && it.country != "Свой" }.take(4)
                    val fresh = async(Dispatchers.IO) { candidates() }
                    suspend fun checkBatch(batch: Map<String, String>): Boolean {
                        val sc = pool.count { it.address.isNotEmpty() && it.sc != null } < 2
                        val yt = pool.count { it.address.isNotEmpty() && it.yt != null } < 2
                        if (!sc && !yt) return false
                        val replies = Channel<RouteResult>(batch.size)
                        batch.forEach { (ip, country) -> launch(Dispatchers.IO) { replies.send(probe(ip, country, sc, yt)) } }
                        repeat(batch.size) {
                            val row = replies.receive()
                            pool += row
                            val message = "Проверено прокси: ${pool.size - 1}"
                            if (row.sc != null || row.yt != null) {
                                val good = pool.filter { it.sc != null || it.yt != null }
                                publish(NetworkState(RouteMode.Auto, best(true), best(false), good + ownRoutes, busy = true, message = message))
                            } else current.value = current.value.copy(message = message)
                        }
                        return true
                    }
                    if (cached.isNotEmpty()) checkBatch(cached.associate { it.address to it.country })
                    val known = (cached + ownRoutes).map { it.address }.toSet()
                    val remaining = fresh.await().filterKeys { it !in known }.entries.take(18 - cached.size)
                    for (batch in remaining.chunked(4)) if (!checkBatch(batch.associate { it.toPair() })) break
                }
                val good = pool.filter { it.sc != null || it.yt != null }.sortedBy { minOf(it.sc ?: Long.MAX_VALUE, it.yt ?: Long.MAX_VALUE) }
                val missing = listOfNotNull("SoundCloud".takeIf { good.none { it.sc != null } }, "YouTube Music".takeIf { good.none { it.yt != null } })
                val message = if (missing.isEmpty()) "Поиск доступен в обоих сервисах" else "Нет ответа: ${missing.joinToString()}"
                if (good.none { it.address.isNotEmpty() }) {
                    current.value = old.copy(message = "Рабочие прокси не найдены. Маршруты не изменены.")
                    return@launch
                }
                publish(NetworkState(RouteMode.Auto, best(true), best(false), good + ownRoutes, message = message))
            } catch (e: CancellationException) { throw e }
            catch (_: Exception) { current.value = current.value.copy(busy = false, message = "Не удалось проверить прокси") }
        }
    }
}
