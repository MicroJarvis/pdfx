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
