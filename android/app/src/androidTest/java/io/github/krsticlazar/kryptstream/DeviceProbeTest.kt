package io.github.krsticlazar.kryptstream

import android.media.MediaCodecInfo.CodecCapabilities
import android.media.MediaCodecList
import android.media.MediaFormat
import android.util.Log
import org.junit.Test
import java.nio.ByteBuffer
import java.security.KeyPairGenerator
import java.security.NoSuchAlgorithmException
import java.security.SecureRandom
import java.util.Locale
import javax.crypto.Cipher
import javax.crypto.KeyAgreement
import javax.crypto.NoSuchPaddingException
import javax.crypto.spec.GCMParameterSpec
import javax.crypto.spec.IvParameterSpec
import javax.crypto.spec.SecretKeySpec

private const val TAG = "KryptStreamProbe"
private const val AES_GCM = "AES/GCM/NoPadding"
private const val CHACHA20_POLY1305 = "ChaCha20/Poly1305/NoPadding"
private const val BUFFER_BYTES = 100_000
private const val WARMUP_ITERATIONS = 32
private const val MEASURED_ITERATIONS = 256

class DeviceProbeTest {
    @Test
    fun reportDeviceCapabilities() {
        val avcCodecs = MediaCodecList(MediaCodecList.ALL_CODECS).codecInfos.mapNotNull { codec ->
            val avc = codec.supportedTypes.firstOrNull { it.equals(MediaFormat.MIMETYPE_VIDEO_AVC, ignoreCase = true) }
            avc?.let { codec to it }
        }
        for ((codec, avc) in avcCodecs) {
            val capabilities = codec.getCapabilitiesForType(avc)
            val role = if (codec.isEncoder) "encoder" else "decoder"
            val lowLatency = capabilities.isFeatureSupported(CodecCapabilities.FEATURE_LowLatency)
            val intraRefresh = capabilities.isFeatureSupported(CodecCapabilities.FEATURE_IntraRefresh)
            Log.i(TAG, "H.264 $role ${codec.name} FEATURE_LowLatency=$lowLatency FEATURE_IntraRefresh=$intraRefresh")
        }
        if (avcCodecs.none { (codec, _) -> codec.isEncoder }) Log.i(TAG, "H.264 encoders unavailable")
        if (avcCodecs.none { (codec, _) -> !codec.isEncoder }) Log.i(TAG, "H.264 decoders unavailable")

        logX25519Provider("KeyAgreement") { KeyAgreement.getInstance("X25519").provider.name }
        logX25519Provider("KeyPairGenerator") { KeyPairGenerator.getInstance("X25519").provider.name }

        val random = SecureRandom()
        val aesKey = SecretKeySpec(ByteArray(32).also(random::nextBytes), "AES")
        val chachaKey = SecretKeySpec(ByteArray(32).also(random::nextBytes), "ChaCha20")
        cipherOrNull(AES_GCM)?.let { cipher ->
            val parameters = GCMParameterSpec(128, ByteArray(12).also(random::nextBytes))
            probeGcmIvReuse(cipher, aesKey, parameters)
            val benchmarkKey = SecretKeySpec(ByteArray(32).also(random::nextBytes), "AES")
            benchmark(Cipher.getInstance(AES_GCM), benchmarkKey)
        }
        cipherOrNull(CHACHA20_POLY1305)?.let { cipher -> benchmark(cipher, chachaKey) }
    }

    private fun logX25519Provider(service: String, providerName: () -> String) {
        val result = try {
            "available (provider=${providerName()})"
        } catch (_: NoSuchAlgorithmException) {
            "unavailable"
        }
        Log.i(TAG, "X25519 $service $result")
    }

    private fun cipherOrNull(transformation: String): Cipher? {
        val cipher = try {
            Cipher.getInstance(transformation)
        } catch (_: NoSuchAlgorithmException) {
            null
        } catch (_: NoSuchPaddingException) {
            null
        }
        Log.i(TAG, "$transformation ${if (cipher == null) "unavailable" else "available"}")
        return cipher
    }

    private fun probeGcmIvReuse(cipher: Cipher, key: SecretKeySpec, parameters: GCMParameterSpec) {
        val plaintext = ByteArray(16)
        cipher.init(Cipher.ENCRYPT_MODE, key, parameters)
        cipher.doFinal(plaintext)
        val result = try {
            cipher.init(Cipher.ENCRYPT_MODE, key, parameters)
            cipher.doFinal(plaintext)
            "accepted (unexpected)"
        } catch (error: Exception) {
            "rejected (expected, ${error.javaClass.simpleName})"
        }
        Log.i(TAG, "AES-GCM key/IV reuse on the same Cipher $result (provider=${cipher.provider.name})")
    }

    private fun benchmark(cipher: Cipher, key: SecretKeySpec) {
        val plaintext = ByteArray(BUFFER_BYTES)
        val ciphertext = ByteArray(BUFFER_BYTES + 16)
        val parameters = List(WARMUP_ITERATIONS + MEASURED_ITERATIONS) { index ->
            // Give every encryption under this key a distinct nonce, including the warmup.
            val nonce = ByteBuffer.allocate(12).putInt(index).array()
            if (key.algorithm == "AES") GCMParameterSpec(128, nonce) else IvParameterSpec(nonce)
        }
        fun encrypt(index: Int) {
            cipher.init(Cipher.ENCRYPT_MODE, key, parameters[index])
            cipher.doFinal(plaintext, 0, plaintext.size, ciphertext)
        }
        repeat(WARMUP_ITERATIONS) { encrypt(it) }
        val started = System.nanoTime()
        repeat(MEASURED_ITERATIONS) { encrypt(WARMUP_ITERATIONS + it) }
        val elapsedSeconds = (System.nanoTime() - started) / 1_000_000_000.0
        val megabytesPerSecond = BUFFER_BYTES * MEASURED_ITERATIONS / 1_000_000.0 / elapsedSeconds
        val rate = String.format(Locale.ROOT, "%.2f", megabytesPerSecond)
        Log.i(TAG, "${cipher.algorithm} encrypt $rate MB/s ($BUFFER_BYTES bytes per buffer, provider=${cipher.provider.name})")
    }
}
