package dev.mcrate.android

import kotlinx.coroutines.*
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.channelFlow
import uniffi.mcrate_ffi.CatalogException
import uniffi.mcrate_ffi.OnlineCatalog
import uniffi.mcrate_ffi.SongInfo
import uniffi.mcrate_ffi.suggestions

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
) {
    private val results = MutableStateFlow(SearchState(source = "all"))
    private var searching: Job? = null
    private var providers = emptyList<Provider>()
    internal val state: StateFlow<SearchState> = results.asStateFlow()
    internal var autoLoadMore = false
        private set

    internal fun searchTracks(query: String, source: String, typing: Boolean = false) {
        searching?.cancel()
        autoLoadMore = false
        providers = if (source == "all") listOf(Provider("soundcloud"), Provider("youtube")) else listOf(Provider(source))
        results.value = SearchState(query = query.trim(), source = source, loading = query.isNotBlank())
        if (query.isNotBlank()) load(providers, typing)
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
            val replies = mutableMapOf<Provider, Reply>()
            channelFlow {
                for (provider in pending) launch {
                    val cursor = provider.cursor
                    send(withContext(searches) { fetch(provider, base.query, cursor) })
                }
            }.collect { reply ->
                ensureActive()
                replies[reply.provider] = reply
                reply.commit()
                val finished = replies.size == pending.size
                // При догрузке дописываем блок целиком, чтобы второй ответ не сдвинул уже показанные строки.
                if (base.tracks.isNotEmpty() && !finished) return@collect
                val ordered = pending.mapNotNull { replies[it] }
                val next = withContext(searches) { merge(base, ordered) }
                ensureActive()
                // Без новых строк подвал останется видимым. Не запрашиваем страницы без остановки.
                if (finished) autoLoadMore = next.tracks.size > base.tracks.size
                val errors = providers.mapNotNull { it.error }
                results.value = next.copy(loading = !finished, error = errors.joinToString("\n").ifEmpty { null })
            }
        }
    }

    private fun fetch(provider: Provider, query: String, cursor: String?): Reply = try {
        val page = catalog().searchPage(provider.source.providerKey(), query, cursor)
        Reply(provider, page.tracks, page.next)
    } catch (cancelled: CancellationException) {
        throw cancelled
    } catch (error: Exception) {
        // Не показываем исходный текст исключений: он может содержать адрес запроса.
        val message = (error as? CatalogException)?.userMessage() ?: "Не удалось выполнить поиск."
        Reply(provider, error = "${sourceName(provider.source)}: $message")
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
