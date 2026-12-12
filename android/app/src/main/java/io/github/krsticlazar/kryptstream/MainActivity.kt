// Connects pairing, direction controls, and Android media surfaces to the session.
package io.github.krsticlazar.kryptstream

import android.Manifest
import android.content.pm.PackageManager
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import com.google.zxing.client.android.Intents
import com.journeyapps.barcodescanner.ScanContract
import com.journeyapps.barcodescanner.ScanOptions
import io.github.krsticlazar.kryptstream.net.AndroidSession
import io.github.krsticlazar.kryptstream.net.ScreenTarget
import io.github.krsticlazar.kryptstream.net.SessionEvent
import io.github.krsticlazar.kryptstream.protocol.Direction
import io.github.krsticlazar.kryptstream.protocol.QrPayload
import io.github.krsticlazar.kryptstream.protocol.parseManualAddress
import io.github.krsticlazar.kryptstream.video.CameraEncoderCapture
import java.net.InetSocketAddress

class MainActivity : ComponentActivity() {
    private var session by mutableStateOf<AndroidSession?>(null)
    private var peer by mutableStateOf<InetSocketAddress?>(null)
    private var rttUs by mutableStateOf<Long?>(null)
    private var direction by mutableStateOf<Direction?>(null)
    private var streamReady by mutableStateOf(false)
    private val screenTarget = ScreenTarget()
    private var status by mutableStateOf("")
    private var error by mutableStateOf(false)
    private var pendingCandidates: List<InetSocketAddress>? = null

    private val cameraPermission = registerForActivityResult(ActivityResultContracts.RequestPermission()) { granted ->
        val candidates = pendingCandidates
        pendingCandidates = null
        if (!granted) {
            showStatus(getString(R.string.stream_camera_permission_needed), isError = true)
        } else if (candidates != null) {
            connect(candidates)
        }
    }

    private val scanner = registerForActivityResult(ScanContract()) { result ->
        val contents = result.contents
        if (contents != null) {
            connectFrom {
                val qr = QrPayload.decode(contents)
                qr.addresses.map { InetSocketAddress(it, qr.port) }
            }
        } else if (result.originalIntent?.getBooleanExtra(Intents.Scan.MISSING_CAMERA_PERMISSION, false) == true) {
            showStatus(getString(R.string.camera_permission_needed), isError = true)
        }
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        setContent {
            val colors = if (isSystemInDarkTheme()) darkColorScheme() else lightColorScheme()
            MaterialTheme(colorScheme = colors) {
                Scaffold(modifier = Modifier.fillMaxSize()) { innerPadding ->
                    PairingScreen(
                        modifier = Modifier.fillMaxSize().padding(innerPadding),
                        connecting = session != null && peer == null,
                        peer = peer,
                        rttUs = rttUs,
                        status = status,
                        error = error,
                        direction = direction,
                        streamReady = streamReady,
                        screenTarget = screenTarget,
                        onScan = ::scan,
                        onConnect = { input -> connectFrom { listOf(parseManualAddress(input)) } },
                        onDisconnect = { session?.disconnect() },
                        onShareCamera = { session?.requestDirection(Direction.ANDROID_CAMERA) },
                    )
                }
            }
        }
    }

    private fun scan() {
        showStatus("")
        scanner.launch(
            ScanOptions()
                .setDesiredBarcodeFormats(ScanOptions.QR_CODE)
                .setPrompt(getString(R.string.scan_prompt))
                .setBeepEnabled(false),
        )
    }

    private fun connectFrom(parse: () -> List<InetSocketAddress>) {
        if (session != null || pendingCandidates != null) return
        val candidates = try {
            parse()
        } catch (invalid: IllegalArgumentException) {
            showStatus(invalid.message ?: getString(R.string.invalid_address), isError = true)
            return
        }
        showStatus("")
        if (checkSelfPermission(Manifest.permission.CAMERA) == PackageManager.PERMISSION_GRANTED) {
            connect(candidates)
        } else {
            pendingCandidates = candidates
            cameraPermission.launch(Manifest.permission.CAMERA)
        }
    }

    private fun connect(candidates: List<InetSocketAddress>) {
        session = AndroidSession.start(candidates, factory = { CameraEncoderCapture(this, it) }, target = screenTarget) { event ->
            runOnUiThread { if (!isDestroyed) handleEvent(event) }
        }
    }

    private fun handleEvent(event: SessionEvent) {
        when (event) {
            is SessionEvent.Paired -> peer = event.peer
            is SessionEvent.RoundTrip -> rttUs = event.microseconds
            is SessionEvent.StreamChanged -> {
                direction = event.direction
                streamReady = event.ready
            }
            else -> {
                session = null
                peer = null
                rttUs = null
                direction = null
                streamReady = false
                when (event) {
                    SessionEvent.PeerClosed -> showStatus(getString(R.string.peer_closed))
                    is SessionEvent.Failed -> showStatus(event.reason, isError = true)
                    else -> showStatus("")
                }
            }
        }
    }

    private fun showStatus(message: String, isError: Boolean = false) {
        status = message
        error = isError
    }

    override fun onDestroy() {
        session?.disconnect()
        super.onDestroy()
    }
}
