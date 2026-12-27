package dev.mcrate.android

import kotlinx.coroutines.*
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.asStateFlow
import uniffi.mcrate_ffi.*

/// Снимки привязаны к владельцу, а не к локальной медиатеке. Список плейлистов не содержит их треков.
internal data class CloudCollection(
    val owner: String? = null, val likes: List<Song> = emptyList(), val lists: List<CloudList> = emptyList(),
    val refreshing: Boolean = false, val likesError: String? = null, val listsError: String? = null,
)

internal fun LibraryState.withAccount(cloud: CloudCollection): LibraryState {
    if (cloud.owner == null) return this
    val remote = cloud.likes.map { it.id }
    val extra = if (remote.isEmpty()) emptyList() else additionalLikes(likes.map { it.id }, remote).map { cloud.likes[it.toInt()] }
    return copy(likes = likes + extra, cloud = cloud, cloudIds = remote.toHashSet(), localIds = likes.mapTo(hashSetOf()) { it.id })
}

/// Все операции с файлом выполняются на той же последовательной очереди, что вход и выход.
/// Сетевые вызовы освобождают её; отменённый запрос не сможет вернуть данные старого аккаунта.
internal class CloudRefresh(
    private val scope: CoroutineScope, private val io: CoroutineDispatcher, private val store: TokenStore,
    private val loadLikes: () -> List<SongInfo>, private val loadLists: () -> List<CloudList>,
) {
    private val current = MutableStateFlow(CloudCollection())
    val state = current.asStateFlow()
    private var polling: Job? = null

    fun cached() {
        val saved = runCatching { store.loadLikes()?.let(::decodeLikesCache) }.getOrNull() ?: return
        current.value = CloudCollection(saved.owner, saved.tracks.map { it.song() })
    }

    fun clear() {
        polling?.cancel()
        polling = null
        current.value = CloudCollection()
    }

    fun connect(owner: String, persist: Boolean) {
        if (owner != current.value.owner) {
            clear()
            store.clearLikes()
            current.value = CloudCollection(owner)
        }
        if (current.value.refreshing) return
        polling?.cancel()
        polling = scope.launch(io) {
            while (isActive) {
                current.value = current.value.copy(refreshing = true, likesError = null, listsError = null)
                coroutineScope {
                    launch { fetchLikes(owner, persist) }
                    launch { fetchLists() }
                }
                ensureActive()
                current.value = current.value.copy(refreshing = false)
                delay(cloudRefreshSeconds().toLong() * 1000L)
            }
        }
    }

    private suspend fun fetchLikes(owner: String, persist: Boolean) {
        try {
            val songs = withContext(Dispatchers.IO) { loadLikes() }
            currentCoroutineContext().ensureActive()
            current.value = current.value.copy(likes = songs.map { it.song() })
            if (persist) runCatching { store.saveLikes(checkNotNull(encodeLikesCache(owner, songs))) }.onFailure {
                current.value = current.value.copy(likesError = "Не удалось сохранить список на устройстве")
            }
        } catch (e: AccountException) {
            currentCoroutineContext().ensureActive()
            current.value = current.value.copy(likesError = e.description())
        }
    }

    private suspend fun fetchLists() {
        try {
            val lists = withContext(Dispatchers.IO) { loadLists() }
            currentCoroutineContext().ensureActive()
            current.value = current.value.copy(lists = lists)
        } catch (e: AccountException) {
            currentCoroutineContext().ensureActive()
            current.value = current.value.copy(listsError = e.description())
        }
    }
}
