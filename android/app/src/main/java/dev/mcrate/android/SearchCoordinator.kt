package dev.mcrate.android

import kotlinx.coroutines.*
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import android.content.SharedPreferences
import uniffi.mcrate_ffi.CatalogException
import uniffi.mcrate_ffi.CloudProfile
import uniffi.mcrate_ffi.OnlineCatalog
import uniffi.mcrate_ffi.SongInfo
import uniffi.mcrate_ffi.suggestions
import uniffi.mcrate_ffi.SearchJob
import kotlin.coroutines.resumeWithException
import kotlin.coroutines.resume

/// Пауза нужна только при редактировании, а не при выборе готовой подсказки.
private const val TYPING_DELAY_MS = 280L

private class Provider(val source: String) {
    var cursor: String? = null
    var error: String? = null
    val visited = mutableSetOf<String>()
    val hasMore get() = cursor != null && error == null
}

private data class Reply(
    val provider: Provider, val tracks: List<SongInfo> = emptyList(), val next: String? = null, val error: String? = null,
)

/// Состояние запроса живёт в главном потоке приложения. В Rust уходит только снимок параметров страницы.
internal class SearchCoordinator(
    private val scope: CoroutineScope,
    private val catalog: () -> OnlineCatalog,
    private val searches: CoroutineDispatcher,
    private val preferences: SharedPreferences,
    private val routes: ProxyRoutes? = null,
) {
    val history = RecentSearches(preferences)
    private val profiles = MutableStateFlow<List<CloudProfile>?>(emptyList())
    val artists = profiles.asStateFlow()
    private var artistSearch: Job? = null
    private val artistIo = Dispatchers.IO.limitedParallelism(2)
    val services = listOf("soundcloud", "youtube")
    private val selected = MutableStateFlow(services.filter { it in preferences.getStringSet("services", null).orEmpty() }.ifEmpty { services })
    val sources = selected.asStateFlow()

    fun toggle(source: String) {
        val current = selected.value
        val next = services.filter { if (it == source) it !in current else it in current }
        if (next.isEmpty() || next == current) return
        preferences.edit().putStringSet("services", next.toSet()).apply()
        selected.value = next
        val state = results.value
        if (state.source == "all" && state.query.isNotEmpty()) searchTracks(state.query, "all")
    }

    private val results = MutableStateFlow(SearchState(source = "all"))
    private var searching: Job? = null
    private var providers = emptyList<Provider>()
    internal val state: StateFlow<SearchState> = results.asStateFlow()
    internal var autoLoadMore = false
        private set

    internal fun searchTracks(query: String, source: String, typing: Boolean = false) {
        searching?.cancel()
        autoLoadMore = false
        providers = if (source == "all") selected.value.map(::Provider) else listOf(Provider(source))
        results.value = SearchState(query = query.trim(), source = source, loading = query.isNotBlank())
        if (query.isNotBlank()) load(providers, typing)
        // Профили не задерживают треки и не перезапрашиваются при пагинации.
        artistSearch?.cancel()
        val text = query.trim()
        val searchArtists = text.isNotEmpty() && providers.any { it.source == "soundcloud" }
        profiles.value = if (searchArtists) null else emptyList()
        if (searchArtists) artistSearch = scope.launch {
            if (typing) delay(TYPING_DELAY_MS)
            profiles.value = withContext(artistIo) {
                try { cancellableSearch { job -> catalog().searchSoundcloudArtists(text, job) } }
                catch (_: CatalogException) { emptyList() } // Останутся авторы из треков.
            }
        }
    }

    internal fun canLoadMore() = providers.any { it.hasMore }

    internal fun loadMore() = load(providers.filter { it.hasMore })

    internal fun retry() = load(providers.filter { it.error != null })

    private fun load(pending: List<Provider>, typing: Boolean = false) {
        if (pending.isEmpty() || searching?.isActive == true) return
        val base = results.value
        results.value = base.copy(loading = true)
        searching = scope.launch {
            if (typing) delay(TYPING_DELAY_MS)
            val tasks = pending.map { provider ->
                val cursor = provider.cursor
                async(searches) { fetch(provider, base.query, cursor) }
            }
            // Быстрые ответы чередуем, но из-за медленного сервиса не блокируем всю выдачу.
            // Уже видимые строки не переставляем после прихода второй страницы.
            var shown = base
            if (tasks.size > 1) {
                val first = kotlinx.coroutines.selects.select<Reply> { tasks.forEach { it.onAwait { reply -> reply } } }
                if (first.tracks.isNotEmpty() && withTimeoutOrNull(250L) { tasks.awaitAll() } == null) {
                    shown = withContext(Dispatchers.Default) { merge(base, listOf(first)) }
                    ensureActive()
                    results.value = shown.copy(loading = true)
                }
            }
            val replies = tasks.awaitAll()
            val next = withContext(Dispatchers.Default) { merge(shown, replies) }
            ensureActive()
            replies.forEach { it.commit() }
            autoLoadMore = next.tracks.size > base.tracks.size
            val errors = providers.mapNotNull { it.error }
            results.value = next.copy(loading = false, error = errors.joinToString("\n").ifEmpty { null })
        }
    }

    private suspend fun fetch(provider: Provider, query: String, cursor: String?): Reply = try {
        val state = routes?.state?.value
        suspend fun request() = cancellableSearch { job -> catalog().searchPage(provider.source.providerKey(), query, cursor, job) }
        val page = try { request() } catch (e: CatalogException.Network) {
            currentCoroutineContext().ensureActive()
            val cloud = provider.source == "soundcloud"
            if (routes?.rotate(cloud, if (cloud) state?.sc else state?.yt) != true) throw e
            request()
        }
        Reply(provider, page.tracks, page.next)
    } catch (cancelled: CancellationException) {
        throw cancelled
    } catch (error: Exception) {
        // Не показываем исходный текст исключений: он может содержать адрес запроса.
        val message = (error as? CatalogException)?.userMessage() ?: "Не удалось выполнить поиск."
        Reply(provider, error = "${sourceName(provider.source)}: $message")
    }
}

/// Отмена корутины должна освободить поток UniFFI до окончания сетевого таймаута.
private suspend fun <T> cancellableSearch(request: (SearchJob) -> T): T = suspendCancellableCoroutine { continuation ->
    SearchJob().use { job ->
        continuation.invokeOnCancellation { runCatching { job.cancel() } }
        try { continuation.resume(request(job)) }
        catch (error: Exception) { continuation.resumeWithException(error) }
    }
}

/// При ошибке сохраняем курсор для повтора; циклический курсор больше не запрашиваем.
private fun Reply.commit() {
    provider.error = error
    if (error == null) provider.cursor = next?.takeIf { it.isNotBlank() && provider.visited.add(it) }
}

/// Сохраняем ранжирование обоих сервисов и хвост более длинной выдачи. Идентификатор уже включает источник.
private fun merge(base: SearchState, replies: List<Reply>): SearchState {
    val seen = base.tracks.mapTo(mutableSetOf()) { it.id }
    val pages = replies.map { reply -> reply.tracks.filter { seen.add(it.id) } }
    val fresh = buildList {
        for (index in 0 until pages.maxOf { it.size }) {
            for (page in pages) page.getOrNull(index)?.let { add(it) }
        }
    }
    val hints = if (base.tracks.isEmpty() && fresh.isNotEmpty()) suggestions(base.query, fresh) else base.suggestions
    return base.copy(tracks = base.tracks + fresh.map { it.song() }, suggestions = hints)
}
