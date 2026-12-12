// Connects the CameraX preview use case directly to the encoder surface.
// CameraX owns the surface until its result callback after unbinding.
package io.github.krsticlazar.kryptstream.video

import android.util.Range
import android.util.Size
import androidx.activity.ComponentActivity
import androidx.camera.core.AspectRatio
import androidx.camera.core.CameraSelector
import androidx.camera.core.CameraState
import androidx.camera.core.Preview
import androidx.camera.core.resolutionselector.AspectRatioStrategy
import androidx.camera.core.resolutionselector.ResolutionSelector
import androidx.camera.core.resolutionselector.ResolutionStrategy
import androidx.camera.lifecycle.ProcessCameraProvider
import androidx.lifecycle.LiveData
import androidx.lifecycle.Observer
import io.github.krsticlazar.kryptstream.net.CaptureOutput
import io.github.krsticlazar.kryptstream.net.VideoCapture
import java.io.IOException
import java.util.concurrent.CompletableFuture
import java.util.concurrent.TimeUnit

internal class CameraEncoderCapture(
    private val activity: ComponentActivity,
    private val output: CaptureOutput,
) : VideoCapture {
    private val encoder = AvcSurfaceEncoder(output)
    private val main = activity.mainExecutor
    private val detached = CompletableFuture<Unit>()
    private val size = Size(CAMERA_WIDTH, CAMERA_HEIGHT)
    // CameraX state below is used only on the main thread.
    private var stopping = false
    private var activeSurfaces = 0
    private var provider: ProcessCameraProvider? = null
    private var preview: Preview? = null
    private var cameraState: LiveData<CameraState>? = null
    private val observer = Observer<CameraState> { state ->
        state.error?.let { output.failed(IOException("Camera capture failed (code ${it.code})", it.cause)) }
    }

    init {
        val ready = ProcessCameraProvider.getInstance(activity.applicationContext)
        ready.addListener({
            if (!stopping) {
                try {
                    bind(ready.get())
                } catch (error: Exception) {
                    output.failed(IOException("Could not start rear camera capture", error))
                }
            }
        }, main)
    }

    private fun bind(cameraProvider: ProcessCameraProvider) {
        provider = cameraProvider
        val useCase = Preview.Builder()
            .setResolutionSelector(
                ResolutionSelector.Builder()
                    .setAspectRatioStrategy(
                        AspectRatioStrategy(AspectRatio.RATIO_16_9, AspectRatioStrategy.FALLBACK_RULE_NONE),
                    )
                    .setResolutionStrategy(ResolutionStrategy(size, ResolutionStrategy.FALLBACK_RULE_NONE))
                    .build(),
            )
            .setTargetFrameRate(Range(CAMERA_FPS, CAMERA_FPS))
            .build()
        preview = useCase
        useCase.setSurfaceProvider(main) { request ->
            if (stopping || request.resolution != size) {
                request.willNotProvideSurface()
                if (!stopping) output.failed(IOException("Camera cannot provide a 1280×720 surface"))
            } else {
                activeSurfaces++
                request.provideSurface(encoder.surface, main) {
                    activeSurfaces--
                    if (stopping && activeSurfaces == 0) detached.complete(Unit)
                }
            }
        }
        val camera = cameraProvider.bindToLifecycle(activity, CameraSelector.DEFAULT_BACK_CAMERA, useCase)
        cameraState = camera.cameraInfo.cameraState.also { it.observe(activity, observer) }
    }

    override fun requestIdr() = encoder.requestIdr()

    override fun close() {
        try {
            main.execute {
                stopping = true
                try {
                    cameraState?.removeObserver(observer)
                    preview?.let { provider?.unbind(it) }
                    if (activeSurfaces == 0) detached.complete(Unit)
                } catch (error: RuntimeException) {
                    detached.completeExceptionally(error)
                }
            }
            detached.get(2, TimeUnit.SECONDS)
        } catch (error: Exception) {
            throw IOException("Could not release camera capture", error)
        } finally {
            encoder.close()
        }
    }
}
