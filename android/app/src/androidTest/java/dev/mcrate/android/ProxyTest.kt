package dev.mcrate.android

import androidx.test.platform.app.InstrumentationRegistry
import kotlinx.coroutines.*
import kotlinx.coroutines.flow.first
import org.junit.Assume.assumeTrue
import org.junit.Test
import java.net.ProxySelector
import java.net.URI

class ProxyTest {
    @Test fun addressesAndHostBoundaries() {
        for (bad in listOf("127.0.0.1:80", "10.2.3.4:80", "169.254.169.254:80", "172.18.2.1:80", "192.168.1.2:80", "localhost:80", "8.8.8.8:0", "8.8.8.8:80000", "user@8.8.8.8:80")) check(publicEndpoint(bad) == null)
        check(publicEndpoint("http://8.8.8.8:443") == "8.8.8.8:443")
        check(publicEndpoint("socks5://8.8.8.8:443") == "socks5h://8.8.8.8:443")
        val state = NetworkState(RouteMode.Auto, "sc", "yt")
        check(routeFor("rr1.googlevideo.com", state) == "yt")
        check(routeFor("i1.sndcdn.com", state) == "sc")
        check(routeFor("api.soundcloud.com.invalid", state) == null)
        check(routeFor("oauth2.googleapis.com", state) == null)
        check(routeFor("notsoundcloud.com", state) == null)
    }

    @Test fun guestCatalog() {
        val inst = InstrumentationRegistry.getInstrumentation()
        assumeTrue(InstrumentationRegistry.getArguments().getString("proxy") == "true")
        val app = inst.targetContext.applicationContext as McrateApplication
        check(app.packageName == "dev.mcrate.android.smoke")
        val routes = app.routes
        try {
            inst.runOnMainSync { routes.refresh() }
            val result = runBlocking { withTimeout(150000) { routes.state.first { !it.busy } } }
            android.util.Log.i("McrateRouteTest", "${result.message} ${result.results.map { Triple(it.country, it.sc, it.yt) }}")
            check(result.mode == RouteMode.Auto && result.results.isNotEmpty()) { result.message.orEmpty() }
            for ((source, cloud) in listOf("soundcloud" to true, "youtube-music" to false)) {
                if (result.results.none { it.delay(cloud) != null }) continue
                inst.runOnMainSync { app.searchTracks("Vivaldi", if (cloud) "soundcloud" else "youtube") }
                val page = runBlocking { withTimeout(33000) { app.search.first { !it.loading } } }
                check(page.tracks.isNotEmpty()) { page.error.orEmpty() }
                android.util.Log.i("McrateRouteTest", "$source search=${page.tracks.size}, rotated=${routes.state.value != result}")
                val location = runCatching { app.resolve(page.tracks.first().id) }
                android.util.Log.i("McrateRouteTest", "$source stream metadata: ${location.exceptionOrNull()?.javaClass?.simpleName ?: "OK"}")
                location.getOrNull()?.let {
                    val check = java.net.URL(it.url).openConnection() as javax.net.ssl.HttpsURLConnection
                    try {
                        check.requestMethod = "HEAD"
                        check.connectTimeout = 5000
                        check.readTimeout = 5000
                        android.util.Log.i("McrateRouteTest", "$source CDN HEAD: ${check.responseCode}")
                    } catch (e: Exception) { android.util.Log.i("McrateRouteTest", "$source CDN: ${e.javaClass.simpleName}") }
                    finally { check.disconnect() }
                }
                val cover = page.tracks.firstNotNullOfOrNull { it.cover }
                if (cover != null) {
                    val url = URI(cover)
                    val proxy = ProxySelector.getDefault().select(url).first()
                    val code = runCatching {
                        val conn = url.toURL().openConnection() as javax.net.ssl.HttpsURLConnection
                        try {
                            conn.requestMethod = "HEAD"
                            conn.connectTimeout = 5000
                            conn.readTimeout = 5000
                            conn.responseCode
                        } finally { conn.disconnect() }
                    }.getOrNull()
                    android.util.Log.i("McrateRouteTest", "$source artwork=${url.host} proxy=${proxy.type()} HTTP=$code")
                }
            }
        } finally { inst.runOnMainSync { routes.disable() } }
    }
}
