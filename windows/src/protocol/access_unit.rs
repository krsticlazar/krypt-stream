//! Checks v1 Annex-B framing and NAL types before an access unit goes to the codec.

pub(crate) const START_CODE: [u8; 4] = [0, 0, 0, 1];

/// Returns NAL types in wire order. The codec checks slice data and parameter-set references.
pub fn validate(bytes: &[u8], is_idr: bool) -> Result<Vec<u8>, &'static str> {
    let mut rest = bytes
        .strip_prefix(&START_CODE)
        .ok_or("missing four-byte start code")?;
    let mut types = Vec::new();
    loop {
        // Look for the shorter suffix so a three-byte start code is detected too.
        let (nal, next) = match rest.windows(3).position(|bytes| bytes == [0, 0, 1]) {
            Some(index) if index > 0 && rest[index - 1] == 0 => {
                (&rest[..index - 1], Some(&rest[index + 3..]))
            }
            Some(_) => return Err("three-byte Annex-B start code"),
            None => (rest, None),
        };
        let header = nal.first().ok_or("empty NAL unit")?;
        if header & 0x80 != 0 || nal.last() == Some(&0) {
            return Err("forbidden NAL header bit or Annex-B padding");
        }
        types.push(header & 0x1f);
        match next {
            Some(bytes) => rest = bytes,
            None => break,
        }
    }

    let has_idr = types.contains(&5);
    let has_non_idr = types.contains(&1);
    if has_idr == has_non_idr || has_idr != is_idr {
        return Err("missing or mixed picture slices, or an incorrect IDR flag");
    }
    if types.iter().any(|kind| matches!(kind, 2..=4)) {
        return Err("partitioned slices are outside v1");
    }
    if has_idr && !types.starts_with(&[7, 8]) {
        return Err("IDR must begin with SPS then PPS");
    }
    Ok(types)
}
