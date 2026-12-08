//! Where to pin each axis: user values to normalized coordinates, and the
//! scalars of variation regions there.
//!
//! The arithmetic follows fontTools' instancer, the reference the output is
//! checked against: normalization and `avar` in floating point, quantized to
//! F2Dot14 once at the end; region scalars in floating point.

use otf_fonts_core::{Tag, Variations};
use read_fonts::tables::variations::{ItemVariationStore, Tuple};
use read_fonts::types::F2Dot14;
use read_fonts::{FontRef, TableProvider};

use super::{bad, round};
use crate::Error;

/// A position on every axis of a font.
pub(crate) struct Location {
    /// Each axis's tag and user value, in `fvar` order.
    pub user: Vec<(Tag, f64)>,
    /// Normalized coordinates (−1 to 1), in `fvar` order.
    pub coords: Vec<f64>,
}

impl Location {
    /// Resolves `variations` against the font's axes. A tag the font has no
    /// axis for is an error; values are clamped to the axis range; axes left
    /// out are pinned at their default.
    pub fn resolve(font: &FontRef<'_>, variations: &Variations) -> Result<Self, Error> {
        let fvar = font.fvar().map_err(|e| bad(format!("fvar: {e}")))?;
        let axes = fvar.axes().map_err(|e| bad(format!("fvar: {e}")))?;
        for &(tag, value) in variations.settings() {
            if !axes.iter().any(|a| a.axis_tag().to_be_bytes() == tag.0) {
                return Err(Error::UnknownAxis(tag));
            }
            if !value.is_finite() {
                return Err(bad(format!("axis {tag} set to {value}")));
            }
        }
        let segment_maps = match font.avar() {
            Ok(avar) => {
                if avar.version().major >= 2 {
                    return Err(bad("avar version 2 is not supported".into()));
                }
                Some(avar.axis_segment_maps())
            }
            Err(_) => None,
        };
        let mut user = Vec::with_capacity(axes.len());
        let mut coords = Vec::with_capacity(axes.len());
        for (i, axis) in axes.iter().enumerate() {
            let tag = Tag(axis.axis_tag().to_be_bytes());
            let min = axis.min_value().to_f64();
            let default = axis.default_value().to_f64();
            let max = axis.max_value().to_f64();
            let value = variations
                .settings()
                .iter()
                .rev()
                .find(|(t, _)| *t == tag)
                .map_or(default, |&(_, v)| f64::from(v));
            let value = value.max(min).min(max);
            let mut v = if value < default && default > min {
                (value - default) / (default - min)
            } else if value > default && max > default {
                (value - default) / (max - default)
            } else {
                0.0
            };
            if let Some(map) = segment_maps.as_ref().and_then(|m| m.get(i)) {
                let map = map.map_err(|e| bad(format!("avar: {e}")))?;
                let pairs: Vec<(f64, f64)> = map
                    .axis_value_maps()
                    .iter()
                    .map(|m| {
                        (
                            m.from_coordinate().to_f32().into(),
                            m.to_coordinate().to_f32().into(),
                        )
                    })
                    .collect();
                v = piecewise_linear(v, &pairs);
            }
            // Quantize to F2Dot14, as fontTools does after avar.
            v = f64::from(round(v * 16384.0)) / 16384.0;
            user.push((tag, value));
            coords.push(v);
        }
        Ok(Self { user, coords })
    }

    /// The user value of axis `tag`, if the font has it.
    pub fn user_value(&self, tag: &[u8; 4]) -> Option<f64> {
        self.user.iter().find(|(t, _)| t.0 == *tag).map(|&(_, v)| v)
    }
}

/// fontTools' `piecewiseLinearMap`: `avar` segments, with values outside
/// them shifted by the nearest segment end.
fn piecewise_linear(v: f64, pairs: &[(f64, f64)]) -> f64 {
    let Some(&(lo_from, lo_to)) = pairs.iter().min_by(|a, b| a.0.total_cmp(&b.0)) else {
        return v;
    };
    let Some(&(hi_from, hi_to)) = pairs.iter().max_by(|a, b| a.0.total_cmp(&b.0)) else {
        return v;
    };
    // A repeated key keeps its last value, as in a Python dict.
    if let Some(&(_, to)) = pairs.iter().rev().find(|p| p.0 == v) {
        return to;
    }
    if v < lo_from {
        return v + lo_to - lo_from;
    }
    if v > hi_from {
        return v + hi_to - hi_from;
    }
    let below = pairs
        .iter()
        .filter(|p| p.0 < v)
        .max_by(|a, b| a.0.total_cmp(&b.0));
    let above = pairs
        .iter()
        .filter(|p| p.0 > v)
        .min_by(|a, b| a.0.total_cmp(&b.0));
    match (below, above) {
        (Some(&(a, va)), Some(&(b, vb))) => {
            let to = |k: f64, fallback: f64| {
                pairs
                    .iter()
                    .rev()
                    .find(|p| p.0 == k)
                    .map_or(fallback, |p| p.1)
            };
            let (va, vb) = (to(a, va), to(b, vb));
            va + (vb - va) * (v - a) / (b - a)
        }
        _ => v,
    }
}

/// One axis's factor in a region's scalar at `v`: OpenType's tent function,
/// with fontTools' treatment of malformed tents (they contribute nothing).
pub(crate) fn axis_factor(v: f64, start: f64, peak: f64, end: f64) -> f64 {
    if peak == 0.0 {
        return 1.0;
    }
    if start > peak || peak > end || (start < 0.0 && end > 0.0) {
        return 0.0;
    }
    if v == peak {
        return 1.0;
    }
    if v <= start || end <= v {
        return 0.0;
    }
    if v < peak {
        (v - start) / (peak - start)
    } else {
        (end - v) / (end - peak)
    }
}

fn f2d14(v: F2Dot14) -> f64 {
    f64::from(v.to_f32())
}

/// The scalar of a `gvar` or `cvar` tuple at `coords`.
pub(crate) fn tuple_scalar(
    coords: &[f64],
    peak: &Tuple<'_>,
    intermediate: Option<(Tuple<'_>, Tuple<'_>)>,
) -> f64 {
    let mut scalar = 1.0;
    for (i, &v) in coords.iter().enumerate() {
        let Some(p) = peak.get(i).map(f2d14) else {
            break;
        };
        let (s, e) = match &intermediate {
            Some((start, end)) => (
                start.get(i).map_or(0.0, f2d14),
                end.get(i).map_or(0.0, f2d14),
            ),
            None => (p.min(0.0), p.max(0.0)),
        };
        scalar *= axis_factor(v, s, p, e);
        if scalar == 0.0 {
            break;
        }
    }
    scalar
}

/// An item variation store with its region scalars at one location.
pub(crate) struct Deltas<'a> {
    store: ItemVariationStore<'a>,
    scalars: Vec<f64>,
}

impl<'a> Deltas<'a> {
    pub fn new(store: ItemVariationStore<'a>, coords: &[f64]) -> Result<Self, Error> {
        let regions = store
            .variation_region_list()
            .map_err(|e| bad(format!("variation regions: {e}")))?;
        let mut scalars = Vec::new();
        for region in regions.variation_regions().iter() {
            let region = region.map_err(|e| bad(format!("variation region: {e}")))?;
            let mut scalar = 1.0;
            for (axis, &v) in region.region_axes().iter().zip(coords) {
                scalar *= axis_factor(
                    v,
                    f2d14(axis.start_coord()),
                    f2d14(axis.peak_coord()),
                    f2d14(axis.end_coord()),
                );
            }
            scalars.push(scalar);
        }
        Ok(Self { store, scalars })
    }

    /// The scalars of the regions `vsindex`'s data uses, in its order: what
    /// a CFF2 `blend` weighs its deltas by.
    pub fn data_scalars(&self, vsindex: u16) -> Result<Vec<f64>, Error> {
        let data = self
            .store
            .item_variation_data()
            .get(usize::from(vsindex))
            .ok_or_else(|| bad(format!("no variation data {vsindex}")))?
            .map_err(|e| bad(format!("variation data: {e}")))?;
        data.region_indexes()
            .iter()
            .map(|r| {
                self.scalars
                    .get(usize::from(r.get()))
                    .copied()
                    .ok_or_else(|| bad("variation data names a missing region".into()))
            })
            .collect()
    }

    /// The delta of item (`outer`, `inner`), unrounded. The no-variation
    /// index (0xFFFF, 0xFFFF) and items past the data have none.
    pub fn delta(&self, outer: u16, inner: u16) -> Result<f64, Error> {
        if outer == 0xFFFF && inner == 0xFFFF {
            return Ok(0.0);
        }
        let Some(data) = self.store.item_variation_data().get(usize::from(outer)) else {
            return Ok(0.0);
        };
        let data = data.map_err(|e| bad(format!("variation data: {e}")))?;
        if inner >= data.item_count() {
            return Ok(0.0);
        }
        let mut sum = 0.0;
        for (region, delta) in data.region_indexes().iter().zip(data.delta_set(inner)) {
            if let Some(&s) = self.scalars.get(usize::from(region.get())) {
                sum += s * f64::from(delta);
            }
        }
        Ok(sum)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tent() {
        assert_eq!(axis_factor(0.5, 0.0, 1.0, 1.0), 0.5);
        assert_eq!(axis_factor(1.0, 0.0, 1.0, 1.0), 1.0);
        assert_eq!(axis_factor(-0.5, 0.0, 1.0, 1.0), 0.0);
        assert_eq!(axis_factor(0.75, 0.0, 0.5, 1.0), 0.5);
        assert_eq!(axis_factor(0.3, 0.0, 0.0, 0.0), 1.0, "axis not in region");
        assert_eq!(axis_factor(0.3, -0.5, 0.5, 1.0), 0.0, "crosses zero");
        assert_eq!(axis_factor(0.3, 0.6, 0.5, 1.0), 0.0, "start after peak");
    }

    #[test]
    fn avar_segments() {
        let map = [(-1.0, -1.0), (0.0, 0.0), (0.5, 0.25), (1.0, 1.0)];
        assert_eq!(piecewise_linear(0.25, &map), 0.125);
        assert_eq!(piecewise_linear(0.75, &map), 0.625);
        assert_eq!(piecewise_linear(0.5, &map), 0.25);
        assert_eq!(piecewise_linear(-0.5, &map), -0.5);
        assert_eq!(piecewise_linear(0.3, &[]), 0.3);
        // Outside the segments: shifted by the nearest end's offset.
        assert_eq!(piecewise_linear(1.5, &[(0.0, 0.0), (1.0, 0.5)]), 1.0);
    }
}
