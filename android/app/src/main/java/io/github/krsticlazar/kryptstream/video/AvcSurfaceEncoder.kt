// Configures the hardware AVC encoder and handles its output on a codec thread.
package io.github.krsticlazar.kryptstream.video

import android.media.MediaCodec
import android.media.MediaCodecInfo
import android.media.MediaCodecList
import android.media.MediaFormat
import android.os.Bundle
import android.os.Handler
import android.os.HandlerThread
import android.view.Surface
import io.github.krsticlazar.kryptstream.net.CaptureOutput
import io.github.krsticlazar.kryptstream.protocol.AvcNormalizer
import java.io.IOException
import java.nio.ByteBuffer
import java.util.concurrent.FutureTask
import java.util.concurrent.TimeUnit

internal const val CAMERA_WIDTH = 1280
internal const val CAMERA_HEIGHT = 720
internal const val CAMERA_FPS = 30
private const val BIT_RATE = 3_000_000
private const val MIME = MediaFormat.MIMETYPE_VIDEO_AVC
private const val PROFILE = MediaCodecInfo.CodecProfileLevel.AVCProfileConstrainedBaseline
private const val LEVEL = MediaCodecInfo.CodecProfileLevel.AVCLevel31
private const val CBR = MediaCodecInfo.EncoderCapabilities.BITRATE_MODE_CBR
private const val SURFACE_COLOR = MediaCodecInfo.CodecCapabilities.COLOR_FormatSurface

internal class AvcSurfaceEncoder(private val output: CaptureOutput) : AutoCloseable {
    private val normalizer = AvcNormalizer()
    private val codec = MediaCodec.createByCodecName(findEncoder())
    private val thread = HandlerThread("camera-encoder").apply { start() }
    private val handler = Handler(thread.looper)
    val surface: Surface

    init {
        var inputSurface: Surface? = null
        try {
            codec.setCallback(callback(), handler)
            codec.configure(format(), null, null, MediaCodec.CONFIGURE_FLAG_ENCODE)
            inputSurface = codec.createInputSurface()
            codec.start()
            surface = inputSurface
        } catch (error: Exception) {
            try {
                codec.release()
            } finally {
                inputSurface?.release()
                thread.quitSafely()
            }
            throw error
        }
    }

    fun requestIdr() {
        try {
            codec.setParameters(Bundle().apply { putInt(MediaCodec.PARAMETER_KEY_REQUEST_SYNC_FRAME, 0) })
        } catch (error: RuntimeException) {
            output.failed(error)
        }
    }

    private fun callback() = object : MediaCodec.Callback() {
        override fun onInputBufferAvailable(codec: MediaCodec, index: Int) = Unit

        override fun onError(codec: MediaCodec, error: MediaCodec.CodecException) = output.failed(error)

        override fun onOutputFormatChanged(codec: MediaCodec, format: MediaFormat) {
            try {
                for (key in listOf("csd-0", "csd-1")) {
                    if (format.containsKey(key)) format.getByteBuffer(key)?.let { normalizer.configure(it.copy()) }
                }
                val width = format.getInteger(MediaFormat.KEY_WIDTH)
                val height = format.getInteger(MediaFormat.KEY_HEIGHT)
                check(width == CAMERA_WIDTH && height == CAMERA_HEIGHT) { "Encoder output is not 1280x720" }
                output.size(width, height)
            } catch (error: RuntimeException) {
                output.failed(error)
            }
        }

        override fun onOutputBufferAvailable(codec: MediaCodec, index: Int, info: MediaCodec.BufferInfo) {
            try {
                if (info.size == 0) return
                val buffer = checkNotNull(codec.getOutputBuffer(index)).duplicate()
                buffer.position(info.offset)
                buffer.limit(info.offset + info.size)
                if (info.flags and MediaCodec.BUFFER_FLAG_CODEC_CONFIG != 0) {
                    normalizer.configure(buffer.copy())
                } else {
                    val picture = try {
                        normalizer.picture(buffer.copy())
                    } catch (_: IllegalArgumentException) {
                        output.dropped()
                        return
                    }
                    if (picture != null) output.picture(picture, info.presentationTimeUs)
                }
            } catch (error: RuntimeException) {
                output.failed(error)
            } finally {
                try {
                    codec.releaseOutputBuffer(index, false)
                } catch (error: RuntimeException) {
                    output.failed(error)
                }
            }
        }
    }

    override fun close() {
        val release = FutureTask {
            try {
                codec.release()
            } finally {
                surface.release()
                thread.quitSafely()
            }
        }
        handler.post(release)
        try {
            release.get(3, TimeUnit.SECONDS)
        } catch (error: Exception) {
            throw IOException("Could not release AVC encoder", error)
        }
    }

    private fun ByteBuffer.copy(): ByteArray = ByteArray(remaining()).also { duplicate().get(it) }
}

private fun format() = MediaFormat.createVideoFormat(MIME, CAMERA_WIDTH, CAMERA_HEIGHT).apply {
    setInteger(MediaFormat.KEY_COLOR_FORMAT, SURFACE_COLOR)
    setInteger(MediaFormat.KEY_PROFILE, PROFILE)
    setInteger(MediaFormat.KEY_LEVEL, LEVEL)
    setInteger(MediaFormat.KEY_BITRATE_MODE, CBR)
    setInteger(MediaFormat.KEY_BIT_RATE, BIT_RATE)
    setInteger(MediaFormat.KEY_FRAME_RATE, CAMERA_FPS)
    setInteger(MediaFormat.KEY_I_FRAME_INTERVAL, 1)
    setInteger(MediaFormat.KEY_MAX_B_FRAMES, 0)
}

private fun findEncoder(): String {
    val encoders = MediaCodecList(MediaCodecList.REGULAR_CODECS).codecInfos
    val encoder = encoders.firstOrNull { info ->
        if (!info.isEncoder || !info.isHardwareAccelerated || MIME !in info.supportedTypes) return@firstOrNull false
        val caps = info.getCapabilitiesForType(MIME)
        val bitrate = caps.encoderCapabilities ?: return@firstOrNull false
        val video = caps.videoCapabilities ?: return@firstOrNull false
        SURFACE_COLOR in caps.colorFormats && caps.profileLevels.any { it.profile == PROFILE } &&
            bitrate.isBitrateModeSupported(CBR) &&
            video.areSizeAndRateSupported(CAMERA_WIDTH, CAMERA_HEIGHT, CAMERA_FPS.toDouble()) &&
            video.bitrateRange.contains(BIT_RATE)
    }
    return encoder?.name ?: throw IOException("No hardware Constrained Baseline AVC encoder supports 720p30 CBR")
}
