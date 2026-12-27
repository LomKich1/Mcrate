package dev.mcrate.android

import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ExperimentalMaterial3ExpressiveApi
import androidx.compose.material3.LoadingIndicator
import androidx.compose.material3.pulltorefresh.PullToRefreshBox
import androidx.compose.material3.pulltorefresh.PullToRefreshDefaults
import androidx.compose.material3.pulltorefresh.rememberPullToRefreshState
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics

@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
internal fun LoadingMark(modifier: Modifier = Modifier, color: Color = androidx.compose.material3.MaterialTheme.colorScheme.primary) {
    val mark = modifier.semantics { contentDescription = "Загрузка" }
    if (LocalReduceMotion.current) LoadingIndicator(progress = { .5f }, modifier = mark, color = color)
    else LoadingIndicator(modifier = mark, color = color)
}

@Composable
internal fun LoadingRow(modifier: Modifier = Modifier) {
    Box(modifier.fillMaxWidth(), contentAlignment = Alignment.Center) { LoadingMark() }
}

@OptIn(ExperimentalMaterial3Api::class, ExperimentalMaterial3ExpressiveApi::class)
@Composable
internal fun RefreshableList(padding: PaddingValues, refreshing: Boolean, refresh: (() -> Unit)?,
    list: LazyListState = rememberLazyListState(), content: LazyListScope.() -> Unit) {
    val body: @Composable () -> Unit = {
        LazyColumn(Modifier.fillMaxSize(), state = list, contentPadding = padding, content = content)
    }
    if (refresh == null) {
        body()
        return
    }
    val state = rememberPullToRefreshState()
    PullToRefreshBox(isRefreshing = refreshing, onRefresh = refresh, state = state, modifier = Modifier.fillMaxSize(),
        indicator = {
            Box(Modifier.align(Alignment.TopCenter).padding(top = padding.calculateTopPadding())) {
                if (!LocalReduceMotion.current) PullToRefreshDefaults.LoadingIndicator(state, refreshing)
                else if (refreshing || state.distanceFraction > 0f) LoadingMark()
            }
        }) { body() }
}
