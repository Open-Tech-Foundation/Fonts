//! CSS Fonts 4 font matching (§5.2 step 4): narrowing a family's faces by
//! width, then style, then weight, with ranges for variable fonts.

use crate::Style;

/// What a face offers, as CSS `@font-face` descriptors: a single value for a
/// static font, a range for a variable font's axis.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct Descriptors {
    /// Weights on the CSS scale, inclusive (`wght`).
    pub weight: (f32, f32),
    /// Widths in percent of normal, inclusive (`wdth`).
    pub width: (f32, f32),
    /// Oblique angles in degrees, clockwise positive, that the face can
    /// draw. An upright face draws 0°. `None` if it can draw none (a static
    /// italic).
    pub oblique: Option<(f32, f32)>,
    /// Italic values the face can draw: 1 for an italic face, a range from
    /// an `ital` axis. `None` for a face with no italic.
    pub italic: Option<(f32, f32)>,
}

impl Descriptors {
    /// A static face with one weight, width and style.
    pub fn new(weight: f32, width: f32, style: Style) -> Self {
        let (oblique, italic) = match style {
            Style::Normal => (Some((0.0, 0.0)), None),
            Style::Italic => (None, Some((1.0, 1.0))),
            Style::Oblique { angle } => {
                let a = angle.unwrap_or(DEFAULT_OBLIQUE);
                (Some((a, a)), None)
            }
        };
        Self {
            weight: (weight, weight),
            width: (width, width),
            oblique,
            italic,
        }
    }

    /// Sets the weight range, swapping a reversed one as CSS does.
    #[must_use]
    pub fn weight_range(mut self, a: f32, b: f32) -> Self {
        self.weight = ordered(a, b);
        self
    }

    /// Sets the width range in percent, swapping a reversed one.
    #[must_use]
    pub fn width_range(mut self, a: f32, b: f32) -> Self {
        self.width = ordered(a, b);
        self
    }

    /// Sets the oblique angles the face can draw (`None` for none).
    #[must_use]
    pub fn oblique_range(mut self, range: Option<(f32, f32)>) -> Self {
        self.oblique = range.map(|(a, b)| ordered(a, b));
        self
    }

    /// Sets the italic values the face can draw (`None` for none).
    #[must_use]
    pub fn italic_range(mut self, range: Option<(f32, f32)>) -> Self {
        self.italic = range.map(|(a, b)| ordered(a, b));
        self
    }
}

fn ordered(a: f32, b: f32) -> (f32, f32) {
    if a <= b { (a, b) } else { (b, a) }
}

/// `oblique` with no angle means 14°.
pub(crate) const DEFAULT_OBLIQUE: f32 = 14.0;

/// The style found for a request: which scale and which value on it.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) enum StyleValue {
    Oblique(f32),
    Italic(f32),
}

/// The values chosen for a request, to apply as variations.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct Chosen {
    pub width: f32,
    pub style: StyleValue,
    pub weight: f32,
}

/// One step of a search: look for values of one kind between `from` and
/// `to` (either order), nearest to `from` first. `to` itself is excluded
/// when `open`: the spec's "…, until 0" steps stop short of 0, which is
/// upright and is reached by its own later step.
#[derive(Copy, Clone)]
struct Probe {
    from: f32,
    to: f32,
    open: bool,
}

const INF: f32 = f32::INFINITY;

fn probe(from: f32, to: f32) -> Probe {
    Probe {
        from,
        to,
        open: false,
    }
}

/// A probe from `from` towards 0, not including 0.
fn until_zero(from: f32) -> Probe {
    Probe {
        from,
        to: 0.0,
        open: true,
    }
}

/// The value nearest `p.from`, within `p`, that `range` contains.
fn nearest_in(range: (f32, f32), p: Probe) -> Option<f32> {
    let (lo, hi) = ordered(p.from, p.to);
    let (a, b) = (range.0.max(lo), range.1.min(hi));
    if a > b {
        return None;
    }
    let v = if p.from <= p.to { a } else { b };
    (!(p.open && v == p.to)).then_some(v)
}

/// The first probe that finds a value in any range wins; within a probe the
/// value nearest its start.
fn search(ranges: &[(f32, f32)], probes: &[Probe]) -> Option<f32> {
    probes.iter().find_map(|&p| {
        let found = ranges.iter().filter_map(|&r| nearest_in(r, p));
        if p.from <= p.to {
            found.reduce(f32::min)
        } else {
            found.reduce(f32::max)
        }
    })
}

fn contains(range: (f32, f32), v: f32) -> bool {
    range.0 <= v && v <= range.1
}

/// Picks the face for `weight`, `width` and `style` among `faces` (all of
/// one family), returning its index and the values chosen. Ties go to the
/// earliest face. `None` only when `faces` is empty or a value is NaN.
pub(crate) fn select(
    faces: &[&Descriptors],
    weight: f32,
    width: f32,
    style: Style,
) -> Option<(usize, Chosen)> {
    let angle_is_nan = matches!(style, Style::Oblique { angle: Some(a) } if a.is_nan());
    if weight.is_nan() || width.is_nan() || angle_is_nan {
        return None;
    }
    let mut left: Vec<(usize, &Descriptors)> = faces.iter().copied().enumerate().collect();

    // Width (font-stretch).
    let widths: Vec<_> = left.iter().map(|(_, d)| d.width).collect();
    let width_probes = if width <= 100.0 {
        [probe(width, -INF), probe(width, INF)]
    } else {
        [probe(width, INF), probe(width, -INF)]
    };
    let w = search(&widths, &width_probes)?;
    left.retain(|(_, d)| contains(d.width, w));

    // Style.
    let chosen_style = select_style(&left, style)?;
    left.retain(|(_, d)| match chosen_style {
        StyleValue::Oblique(v) => d.oblique.is_some_and(|r| contains(r, v)),
        StyleValue::Italic(v) => d.italic.is_some_and(|r| contains(r, v)),
    });

    // Weight.
    let weights: Vec<_> = left.iter().map(|(_, d)| d.weight).collect();
    let weight_probes: Vec<Probe> = if (400.0..=500.0).contains(&weight) {
        vec![probe(weight, 500.0), probe(weight, -INF), probe(500.0, INF)]
    } else if weight < 400.0 {
        vec![probe(weight, -INF), probe(weight, INF)]
    } else {
        vec![probe(weight, INF), probe(weight, -INF)]
    };
    let wt = search(&weights, &weight_probes)?;
    let (index, _) = left.iter().find(|(_, d)| contains(d.weight, wt))?;
    Some((
        *index,
        Chosen {
            width: w,
            style: chosen_style,
            weight: wt,
        },
    ))
}

#[derive(Copy, Clone)]
enum Kind {
    Oblique,
    Italic,
}

fn select_style(left: &[(usize, &Descriptors)], style: Style) -> Option<StyleValue> {
    use Kind::{Italic, Oblique};
    // Oblique angles are negated for a negative request ("the negated values
    // and opposite directions"); italic values are not angles and keep
    // their direction.
    let (steps, sign): (Vec<(Kind, Probe)>, f32) = match style {
        Style::Italic => (
            vec![
                (Italic, probe(1.0, INF)),
                (Italic, until_zero(1.0)),
                (Oblique, probe(11.0, INF)),
                (Oblique, until_zero(11.0)),
                (Italic, probe(0.0, -INF)),
                (Oblique, probe(0.0, -INF)),
            ],
            1.0,
        ),
        Style::Normal => (
            vec![
                (Oblique, probe(0.0, INF)),
                (Italic, probe(0.0, INF)),
                (Oblique, probe(0.0, -INF)),
                (Italic, probe(0.0, -INF)),
            ],
            1.0,
        ),
        Style::Oblique { angle } => {
            let angle = angle.unwrap_or(DEFAULT_OBLIQUE);
            let sign = if angle < 0.0 { -1.0 } else { 1.0 };
            let a = angle * sign;
            let steps = if a >= 11.0 {
                vec![
                    (Oblique, probe(a, INF)),
                    (Oblique, until_zero(a)),
                    (Italic, probe(1.0, INF)),
                    (Italic, until_zero(1.0)),
                    (Oblique, probe(0.0, -INF)),
                    (Italic, probe(0.0, -INF)),
                ]
            } else {
                vec![
                    (Oblique, until_zero(a)),
                    (Oblique, probe(a, INF)),
                    (Italic, until_zero(1.0)),
                    (Italic, probe(1.0, INF)),
                    (Oblique, probe(0.0, -INF)),
                    (Italic, probe(0.0, -INF)),
                ]
            };
            (steps, sign)
        }
    };
    let flip = |r: (f32, f32)| ordered(r.0 * sign, r.1 * sign);
    let obliques: Vec<_> = left
        .iter()
        .filter_map(|(_, d)| d.oblique.map(flip))
        .collect();
    let italics: Vec<_> = left.iter().filter_map(|(_, d)| d.italic).collect();
    steps.iter().find_map(|&(kind, p)| match kind {
        Oblique => search(&obliques, &[p]).map(|v| StyleValue::Oblique(v * sign)),
        Italic => search(&italics, &[p]).map(StyleValue::Italic),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pick(faces: &[Descriptors], weight: f32, width: f32, style: Style) -> usize {
        let refs: Vec<&Descriptors> = faces.iter().collect();
        select(&refs, weight, width, style).unwrap().0
    }

    #[test]
    fn nearest_value_in_a_probe() {
        assert_eq!(nearest_in((300.0, 700.0), probe(400.0, 500.0)), Some(400.0));
        assert_eq!(nearest_in((300.0, 350.0), probe(400.0, -INF)), Some(350.0));
        assert_eq!(nearest_in((600.0, 700.0), probe(400.0, 500.0)), None);
        assert_eq!(nearest_in((600.0, 700.0), probe(500.0, INF)), Some(600.0));
    }

    #[test]
    fn variable_weight_range_returns_the_requested_weight() {
        let faces = [Descriptors::new(400.0, 100.0, Style::Normal).weight_range(100.0, 900.0)];
        let refs: Vec<&Descriptors> = faces.iter().collect();
        let (_, chosen) = select(&refs, 650.0, 100.0, Style::Normal).unwrap();
        assert_eq!(chosen.weight, 650.0);
        let (_, chosen) = select(&refs, 950.0, 100.0, Style::Normal).unwrap();
        assert_eq!(chosen.weight, 900.0);
    }

    #[test]
    fn empty_or_nan_finds_nothing() {
        assert!(select(&[], 400.0, 100.0, Style::Normal).is_none());
        let face = Descriptors::new(400.0, 100.0, Style::Normal);
        assert!(select(&[&face], f32::NAN, 100.0, Style::Normal).is_none());
    }

    #[test]
    fn reversed_ranges_are_swapped() {
        let d = Descriptors::new(400.0, 100.0, Style::Normal).weight_range(700.0, 300.0);
        assert_eq!(d.weight, (300.0, 700.0));
    }

    #[test]
    fn ties_go_to_the_first_face() {
        let faces = [
            Descriptors::new(400.0, 100.0, Style::Normal),
            Descriptors::new(400.0, 100.0, Style::Normal),
        ];
        assert_eq!(pick(&faces, 400.0, 100.0, Style::Normal), 0);
    }
}
