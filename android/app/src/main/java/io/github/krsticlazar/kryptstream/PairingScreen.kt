// Shows pairing and direction controls, network RTT, and the Windows stream in Compose.
package io.github.krsticlazar.kryptstream

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import io.github.krsticlazar.kryptstream.net.ScreenTarget
import io.github.krsticlazar.kryptstream.protocol.Direction
import io.github.krsticlazar.kryptstream.video.ScreenVideo
import java.net.InetSocketAddress

@Composable
internal fun PairingScreen(
    modifier: Modifier,
    connecting: Boolean,
    peer: InetSocketAddress?,
    rttUs: Long?,
    status: String,
    error: Boolean,
    direction: Direction?,
    streamReady: Boolean,
    screenTarget: ScreenTarget,
    onScan: () -> Unit,
    onConnect: (String) -> Unit,
    onDisconnect: () -> Unit,
    onDirection: (Direction) -> Unit,
) {
    var address by rememberSaveable { mutableStateOf("") }
    val focus = LocalFocusManager.current
    Column(
        modifier.imePadding().verticalScroll(rememberScrollState()).padding(24.dp),
        verticalArrangement = Arrangement.spacedBy(16.dp),
    ) {
        Text(stringResource(R.string.app_name), style = MaterialTheme.typography.headlineMedium)
        when {
            peer != null -> {
                Text(stringResource(R.string.connected_peer, peer.address.hostAddress.orEmpty(), peer.port))
                Text(
                    if (rttUs == null) stringResource(R.string.rtt_pending)
                    else stringResource(R.string.rtt_ms, rttUs / 1000.0),
                )
                if (direction == Direction.WINDOWS_SCREEN) {
                    ScreenVideo(screenTarget, Modifier.fillMaxWidth())
                }
                val requested = if (direction == Direction.WINDOWS_SCREEN) {
                    Direction.ANDROID_CAMERA
                } else {
                    Direction.WINDOWS_SCREEN
                }
                Button(enabled = streamReady, onClick = { onDirection(requested) }) {
                    Text(
                        stringResource(
                            if (requested == Direction.ANDROID_CAMERA) R.string.share_camera
                            else R.string.show_windows_screen,
                        ),
                    )
                }
                Button(onClick = onDisconnect) { Text(stringResource(R.string.disconnect)) }
            }
            connecting -> {
                Text(stringResource(R.string.connecting))
                Button(onClick = onDisconnect) { Text(stringResource(android.R.string.cancel)) }
            }
            else -> {
                Button(onClick = onScan) { Text(stringResource(R.string.scan_qr)) }
                OutlinedTextField(
                    value = address,
                    onValueChange = { address = it },
                    modifier = Modifier.fillMaxWidth(),
                    label = { Text(stringResource(R.string.manual_address)) },
                    placeholder = { Text(stringResource(R.string.address_example)) },
                    singleLine = true,
                    keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Uri),
                )
                Button(
                    enabled = address.isNotEmpty(),
                    onClick = {
                        focus.clearFocus()
                        onConnect(address)
                    },
                ) { Text(stringResource(R.string.connect)) }
            }
        }
        if (status.isNotEmpty()) {
            Text(
                status,
                modifier = Modifier.semantics { liveRegion = LiveRegionMode.Polite },
                color = if (error) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.onSurface,
            )
        }
    }
}
