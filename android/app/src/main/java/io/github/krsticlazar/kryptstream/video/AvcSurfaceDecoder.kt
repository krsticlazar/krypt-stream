// Feeds AVC access units to MediaCodec callbacks and renders each decoded picture immediately.
package io.github.krsticlazar.kryptstream.video

import android.media.MediaCodec
import android.media.MediaCodecInfo.CodecCapabilities.FEATURE_LowLatency
import android.media.MediaCodecList
import android.media.MediaFormat
import android.os.Handler
import android.os.HandlerThread
import android.view.Surface
import io.github.krsticlazar.kryptstream.net.DecodeEvent
import io.github.krsticlazar.kryptstream.net.MAX_FRAME_SIZE
import io.github.krsticlazar.kryptstream.net.ScreenDecoder
import io.github.krsticlazar.kryptstream.protocol.AvcConfig
import java.io.IOException
import java.nio.ByteBuffer

internal class AvcSurfaceDecoder(surface: Surface, config: AvcConfig) : ScreenDecoder {
    private class Picture(val bytes: ByteArray, val token: Long)

    private val lock = Any()
    private val inputs = ArrayDeque<Int>()
    private val pictures = ArrayDeque<Picture>()
    private val events = ArrayDeque<DecodeEvent>()
    private var closed = false
    private var failed = false
    private val mime = MediaFormat.MIMETYPE_VIDEO_AVC
    private val format = MediaFormat.createVideoFormat(mime, config.width, config.height)
    private val codec = MediaCodec.createByCodecName(
        MediaCodecList(MediaCodecList.REGULAR_CODECS).findDecoderForFormat(format)
            ?: throw IOException("No AVC decoder supports the stream dimensions"),
    )
    private val thread = HandlerThread("avc-decoder")

    init {
        try {
            thread.start()
            val handler = Handler(thread.looper)
            format.apply {
                setByteBuffer("csd-0", ByteBuffer.wrap(config.sps))
                setByteBuffer("csd-1", ByteBuffer.wrap(config.pps))
                setInteger(MediaFormat.KEY_MAX_INPUT_SIZE, MAX_FRAME_SIZE)
                if (codec.codecInfo.getCapabilitiesForType(mime).isFeatureSupported(FEATURE_LowLatency)) {
                    setInteger(MediaFormat.KEY_LOW_LATENCY, 1)
                }
            }
            codec.setCallback(callback(), handler)
            codec.configure(format, surface, null, 0)
            codec.setOnFrameRenderedListener({ _, _, _ ->
                synchronized(lock) {
                    if (!closed) events.add(DecodeEvent.Displayed(System.nanoTime()))
                }
            }, handler)
            codec.start()
        } catch (error: Exception) {
            close()
            throw error
        }
    }

    private fun callback() = object : MediaCodec.Callback() {
        override fun onInputBufferAvailable(codec: MediaCodec, index: Int) = synchronized(lock) {
            if (!closed && !failed) {
                inputs.add(index)
                feed()
            }
        }

        override fun onOutputBufferAvailable(codec: MediaCodec, index: Int, info: MediaCodec.BufferInfo) {
            synchronized(lock) {
                if (closed || failed) return
                try {
                    if (info.size > 0 && info.flags and MediaCodec.BUFFER_FLAG_CODEC_CONFIG == 0) {
                        codec.releaseOutputBuffer(index, System.nanoTime())
                        events.add(DecodeEvent.Decoded(info.presentationTimeUs))
                    } else {
                        codec.releaseOutputBuffer(index, false)
                    }
                } catch (_: IllegalStateException) {
                    fail()
                }
            }
        }

        override fun onOutputFormatChanged(codec: MediaCodec, format: MediaFormat) = Unit

        override fun onError(codec: MediaCodec, error: MediaCodec.CodecException) = synchronized(lock) {
            if (!closed) fail()
        }
    }

    override fun submit(bytes: ByteArray, token: Long): Boolean = synchronized(lock) {
        if (closed || failed) return false
        pictures.add(Picture(bytes, token))
        feed()
        // A queueing failure is reported through the same event path as a codec callback failure.
        true
    }

    private fun feed() {
        try {
            while (pictures.isNotEmpty() && inputs.isNotEmpty()) {
                val index = inputs.removeFirst()
                val picture = pictures.removeFirst()
                val input = checkNotNull(codec.getInputBuffer(index))
                check(input.remaining() >= picture.bytes.size)
                input.put(picture.bytes)
                codec.queueInputBuffer(index, 0, picture.bytes.size, picture.token, 0)
            }
        } catch (_: IllegalStateException) {
            fail()
        }
    }

    private fun fail() {
        if (!failed) events.add(DecodeEvent.Failed)
        failed = true
    }

    override fun takeEvents(): List<DecodeEvent> = synchronized(lock) {
        events.toList().also { events.clear() }
    }

    override fun close() {
        synchronized(lock) {
            if (closed) return
            closed = true
            pictures.clear()
            inputs.clear()
        }
        try {
            codec.release()
        } finally {
            thread.quitSafely()
        }
    }
}
