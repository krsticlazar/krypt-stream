// Extracts leading AVC codec configuration and picture dimensions from a validated v1 IDR.
package io.github.krsticlazar.kryptstream.protocol

internal class AvcConfig(val sps: ByteArray, val pps: ByteArray, val width: Int, val height: Int) {
    fun matches(other: AvcConfig): Boolean = sps.contentEquals(other.sps) && pps.contentEquals(other.pps)

    fun pictureBytes(idr: ByteArray): ByteArray = idr.copyOfRange(sps.size + pps.size, idr.size)

    companion object {
        fun fromIdr(bytes: ByteArray): AvcConfig {
            validateAccessUnit(bytes, true)
            val ppsStart = nextStart(bytes, 5)
            val pictureStart = nextStart(bytes, ppsStart + 5)
            val (width, height) = dimensions(bytes.copyOfRange(4, ppsStart))
            return AvcConfig(bytes.copyOfRange(0, ppsStart), bytes.copyOfRange(ppsStart, pictureStart), width, height)
        }

        private fun nextStart(bytes: ByteArray, from: Int): Int =
            (from..bytes.size - 4).first { index ->
                bytes[index] == 0.toByte() && bytes[index + 1] == 0.toByte() &&
                    bytes[index + 2] == 0.toByte() && bytes[index + 3] == 1.toByte()
            }

        private fun dimensions(sps: ByteArray): Pair<Int, Int> = RbspBits(sps, 4).run {
            require(sps.size >= 5) { "Truncated SPS" }
            // The three profile identifiers that can signal Constrained Baseline (RFC 6184, Table 5).
            val constrained = when (sps[1].toInt()) {
                66 -> sps[2].toInt() and 0x40 == 0x40
                77 -> sps[2].toInt() and 0x80 == 0x80
                88 -> sps[2].toInt() and 0xc0 == 0xc0
                else -> false
            }
            require(constrained) { "SPS is outside Constrained Baseline" }
            ue() // seq_parameter_set_id
            ue() // log2_max_frame_num_minus4
            when (ue()) { // pic_order_cnt_type
                0 -> ue() // log2_max_pic_order_cnt_lsb_minus4
                1 -> {
                    bit() // delta_pic_order_always_zero_flag
                    se() // offset_for_non_ref_pic
                    se() // offset_for_top_to_bottom_field
                    val count = ue()
                    require(count <= 255)
                    repeat(count) { se() }
                }
                2 -> Unit
                else -> throw IllegalArgumentException("Invalid picture order count type")
            }
            ue() // max_num_ref_frames
            bit() // gaps_in_frame_num_value_allowed_flag
            val codedWidth = (ue() + 1L) * 16
            val mapUnitHeight = (ue() + 1L) * 16
            val frameOnly = bit()
            if (frameOnly == 0) bit() // mb_adaptive_frame_field_flag
            bit() // direct_8x8_inference_flag

            var width = codedWidth
            var height = mapUnitHeight * (2 - frameOnly)
            if (bit() == 1) {
                // Baseline AVC uses 4:2:0 chroma, which defines the crop units.
                width -= (ue().toLong() + ue()) * 2
                height -= (ue().toLong() + ue()) * 2 * (2 - frameOnly)
            }
            require(width in 1..65_535 && height in 1..65_535) { "Invalid AVC picture dimensions" }
            width.toInt() to height.toInt()
        }
    }
}
