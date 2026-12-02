//! Rebuilding `hmtx` from WOFF2's transformed `hmtx` (WOFF2 §5.4): left side
//! bearings left out of the stream are each glyph's `xMin`.

use crate::Error;
use crate::error::malformed;
use crate::read::Reader;

/// `hhea_metrics` is `hhea.numberOfHMetrics`; `x_mins` holds every glyph's
/// `xMin` (0 for empty glyphs), so its length is the glyph count.
///
/// The rebuilt table keeps `numberOfHMetrics` long metrics, as the font had.
/// fontTools recompiles the table and drops trailing repeated advances
/// without changing `hhea`, which leaves the two disagreeing whenever the
/// font had any (docs/UPSTREAM.md); that is the one place the output is
/// meant to differ from fontTools'.
pub(crate) fn reconstruct(
    data: &[u8],
    hhea_metrics: u16,
    x_mins: &[i16],
) -> Result<Vec<u8>, Error> {
    let mut r = Reader::new(data, "transformed hmtx");
    let flags = r.u8()?;
    if flags & 0xFC != 0 {
        return Err(malformed("reserved transformed hmtx flags are set"));
    }
    let has_lsb = flags & 1 == 0;
    let has_side_bearings = flags & 2 == 0;
    if has_lsb && has_side_bearings {
        return Err(malformed(
            "a transformed hmtx table must omit some bearings",
        ));
    }
    let glyphs = x_mins.len();
    let metrics = usize::from(hhea_metrics).min(glyphs);
    if metrics == 0 {
        return Err(malformed("hhea.numberOfHMetrics is 0"));
    }
    let mut advances = Vec::with_capacity(metrics);
    for _ in 0..metrics {
        advances.push(r.u16()?);
    }
    let mut bearings = Vec::with_capacity(glyphs);
    for (i, x_min) in x_mins.iter().enumerate() {
        let stored = if i < metrics {
            has_lsb
        } else {
            has_side_bearings
        };
        bearings.push(if stored { r.i16()? } else { *x_min });
    }
    if !r.is_empty() {
        return Err(malformed("the transformed hmtx table is too long"));
    }
    let mut out = Vec::with_capacity(4 * metrics + 2 * (glyphs - metrics));
    for (i, bearing) in bearings.iter().enumerate() {
        if let Some(advance) = advances.get(i) {
            out.extend_from_slice(&advance.to_be_bytes());
        }
        out.extend_from_slice(&bearing.to_be_bytes());
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    #[test]
    fn omitted_bearings_come_from_x_min() {
        // Three glyphs, two long metrics; lsbs omitted, the last side
        // bearing stored.
        let data = [1, 0, 10, 0, 20, 0xFF, 0xFF];
        let out = reconstruct(&data, 2, &[5, 6, 7]).unwrap();
        assert_eq!(out, [0, 10, 0, 5, 0, 20, 0, 6, 0xFF, 0xFF]);
        // Side bearings omitted instead.
        let data = [2, 0, 10, 0, 20, 0, 1, 0, 2];
        let out = reconstruct(&data, 2, &[5, 6, 7]).unwrap();
        assert_eq!(out, [0, 10, 0, 1, 0, 20, 0, 2, 0, 7]);
        // More metrics than glyphs: capped.
        let data = [3, 0, 10];
        assert_eq!(reconstruct(&data, 9, &[4]).unwrap(), [0, 10, 0, 4]);
    }

    #[test]
    fn bad_flags_and_lengths_are_errors() {
        assert!(
            reconstruct(&[0, 0, 10, 0, 1], 1, &[0]).is_err(),
            "nothing omitted"
        );
        assert!(
            reconstruct(&[4 | 3, 0, 10], 1, &[0]).is_err(),
            "reserved bits"
        );
        assert!(reconstruct(&[3, 0, 10, 0], 1, &[0]).is_err(), "too long");
        assert!(reconstruct(&[3, 0], 1, &[0]).is_err(), "too short");
        assert!(reconstruct(&[3], 0, &[0]).is_err(), "no metrics");
        assert!(reconstruct(&[], 1, &[0]).is_err(), "empty");
    }
}
