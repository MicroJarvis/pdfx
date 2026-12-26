//! Input uses top-left page points after visible-box clipping and UserUnit.
use pdfx_contracts::{ErrorCode, Point};

#[derive(Clone, Copy, Debug)]
pub enum IntrinsicRotation {
    Deg0,
    Deg90,
    Deg180,
    Deg270,
}

pub fn normalize(
    [x, y]: [f64; 2],
    [width, height]: [f64; 2],
    rotation: IntrinsicRotation,
) -> Result<Point, ErrorCode> {
    if !width.is_finite()
        || !height.is_finite()
        || width <= 0.
        || height <= 0.
        || !(0.0..=width).contains(&x)
        || !(0.0..=height).contains(&y)
    {
        return Err(ErrorCode::GeometryUnsafe);
    }
    let uv = match rotation {
        IntrinsicRotation::Deg0 => [x / width, y / height],
        IntrinsicRotation::Deg90 => [(height - y) / height, x / width],
        IntrinsicRotation::Deg180 => [(width - x) / width, (height - y) / height],
        IntrinsicRotation::Deg270 => [y / height, (width - x) / width],
    };
    Point::try_from(uv).map_err(|_| ErrorCode::GeometryUnsafe)
}

#[cfg(test)]
mod tests {
    use super::{IntrinsicRotation::*, *};

    #[test]
    fn g1_corners_and_quarter_turns() {
        let page = [600., 800.];
        for (rotation, expected) in [
            (Deg0, [0.2, 0.25]),
            (Deg90, [0.75, 0.2]),
            (Deg180, [0.8, 0.75]),
            (Deg270, [0.25, 0.8]),
        ] {
            assert_eq!(
                normalize([120., 200.], page, rotation).unwrap().uv(),
                expected
            );
        }
        assert_eq!(
            normalize([240., 360.], page, Deg90).unwrap().uv(),
            [0.55, 0.4]
        );
    }

    #[test]
    fn unsafe_inputs_are_not_clamped() {
        for size in [0., -1., f64::NAN, f64::INFINITY] {
            assert!(normalize([0., 0.], [1., size], Deg0).is_err());
        }
        assert!(normalize([1.01, 0.], [1., 1.], Deg90).is_err());
    }
}

/// Default PDF user space to visual-normalized-v1. View transforms deliberately
/// have no representation here. Only clip *new* PDF primitives to the page.
#[derive(Clone, Copy, Debug)]
pub struct Visible {
    bounds: [f64; 4],
    unit: f64,
    size: [f64; 2],
    rotation: IntrinsicRotation,
}

impl Visible {
    pub fn new(
        media: [f64; 4],
        crop: [f64; 4],
        unit: f64,
        degrees: u16,
    ) -> Result<Self, ErrorCode> {
        let [l, b, r, t] = media;
        let [x, y, z, w] = crop;
        let [l, b, r, t] = [l.max(x), b.max(y), r.min(z), t.min(w)];
        let size = [(r - l) * unit, (t - b) * unit];
        if !media.iter().chain(&crop).all(|v| v.is_finite())
            || !(unit > 0. && unit <= 75000.)
            || !size.iter().all(|&v| v > 0. && v <= 100_000.)
        {
            return Err(ErrorCode::GeometryUnsafe);
        }
        use IntrinsicRotation::*;
        let rotation = match degrees {
            0 => Deg0,
            90 => Deg90,
            180 => Deg180,
            270 => Deg270,
            _ => return Err(ErrorCode::GeometryUnsafe),
        };
        Ok(Self {
            bounds: [l, b, r, t],
            unit,
            size,
            rotation,
        })
    }

    pub fn point(&self, [x, y]: [f64; 2]) -> Result<Point, ErrorCode> {
        let [l, _, _, t] = self.bounds;
        normalize(
            [(x - l) * self.unit, (t - y) * self.unit],
            self.size,
            self.rotation,
        )
    }

    pub fn pdf(&self, point: Point) -> [f64; 2] {
        use IntrinsicRotation::*;
        let [u, v] = point.uv();
        let [x, y] = match self.rotation {
            Deg0 => [u, v],
            Deg90 => [v, 1. - u],
            Deg180 => [1. - u, 1. - v],
            Deg270 => [1. - v, u],
        };
        let [l, _, _, t] = self.bounds;
        [
            l + x * self.size[0] / self.unit,
            t - y * self.size[1] / self.unit,
        ]
    }

    pub fn glyph(&self, raw: [f64; 4]) -> Result<Option<pdfx_contracts::Rect>, ErrorCode> {
        let [x, y, z, w] = raw;
        if !raw.iter().all(|v| v.is_finite()) || x >= z || y >= w {
            return Err(ErrorCode::GeometryUnsafe);
        }
        let [l, b, r, t] = self.bounds;
        let (x, y, z, w) = (l.max(x), b.max(y), r.min(z), t.min(w));
        if x >= z || y >= w {
            return Ok(None);
        }
        let [a, c] = self.point([x, y])?.uv();
        let [d, e] = self.point([z, w])?.uv();
        pdfx_contracts::Rect::try_from([a.min(d), c.min(e), a.max(d), c.max(e)])
            .map(Some)
            .map_err(|_| ErrorCode::GeometryUnsafe)
    }
}
