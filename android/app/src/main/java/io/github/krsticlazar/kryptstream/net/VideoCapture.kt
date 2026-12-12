// Defines the capture boundary so the TCP and UDP sender can run on a plain JVM.
package io.github.krsticlazar.kryptstream.net

import io.github.krsticlazar.kryptstream.protocol.AvcPicture

internal typealias CaptureFactory = (CaptureOutput) -> VideoCapture

internal interface VideoCapture : AutoCloseable {
    fun requestIdr()
}

internal interface CaptureOutput {
    fun size(width: Int, height: Int)
    // Camera2 uses the monotonic clock for direct MediaCodec output surfaces.
    fun picture(picture: AvcPicture, presentationUs: Long)
    fun dropped()
    fun failed(error: Exception)
}
