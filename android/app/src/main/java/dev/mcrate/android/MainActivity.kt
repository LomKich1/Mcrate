package dev.mcrate.android

import android.content.ComponentName
import android.content.Intent
import androidx.activity.viewModels
import android.os.Bundle
import android.widget.Toast
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.contract.ActivityResultContracts.OpenMultipleDocuments
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.core.content.ContextCompat
import androidx.lifecycle.lifecycleScope
import androidx.media3.session.MediaController
import androidx.media3.session.SessionToken
import com.google.common.util.concurrent.ListenableFuture
import kotlinx.coroutines.launch
import java.util.concurrent.ExecutionException

class MainActivity : ComponentActivity() {
    internal val receiver by viewModels<PlaylistReceiver>()
    private var connection: ListenableFuture<MediaController>? = null
    private var controller by mutableStateOf<MediaController?>(null)
    private var failed by mutableStateOf(false)
    private val picker = registerForActivityResult(OpenMultipleDocuments()) { uris ->
        if (uris.isNotEmpty()) lifecycleScope.launch {
            val skipped = (application as McrateApplication).importDocuments(uris)
            if (skipped > 0) Toast.makeText(this@MainActivity, "Нет доступа к файлам: $skipped", Toast.LENGTH_LONG).show()
        }
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        if (savedInstanceState == null) intent.playlistUri()?.let(receiver::open)
        setContent {
            LibraryScreen(controller, failed, receiver) { picker.launch(arrayOf("audio/*")) }
        }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        intent.playlistUri()?.let(receiver::open)
    }

    override fun onStart() {
        super.onStart()
        failed = false
        val token = SessionToken(this, ComponentName(this, PlaybackService::class.java))
        val future = MediaController.Builder(this, token).buildAsync()
        connection = future
        future.addListener({
            if (connection === future && !future.isCancelled) {
                try {
                    controller = future.get()
                } catch (_: ExecutionException) {
                    failed = true
                }
            }
        }, ContextCompat.getMainExecutor(this))
    }

    override fun onStop() {
        val future = connection
        connection = null
        controller = null
        future?.let { MediaController.releaseFuture(it) }
        super.onStop()
    }
}
