use pdfx_contracts::Point;
use pdfx_geometry::Visible;

#[test]
fn visual_roundtrip() {
    let mut seed = 0x50444658_u64;
    let mut sample = || {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
        (seed >> 11) as f64 / (1_u64 << 53) as f64
    };
    let mut errors = [const { Vec::new() }; 4];
    for i in 0..10_000 {
        let k = i % 4;
        let l = sample() * 500. - 400.;
        let b = sample() * 300. - 200.;
        let w = 50. + sample() * 650.;
        let h = 200. + sample() * 800.;
        let (r, t) = (l + w, b + h);
        let media = [l - 30., b, r, t + 50.];
        let crop = [l, b - 10., r + 15., t];
        let u = [0.25, 1., 1.5, 2., 3.][i / 4 % 5];
        let page = Visible::new(media, crop, u, k as u16 * 90).unwrap();
        let [x, y] = match i / 4 % 10 {
            0 => [0., 0.],
            1 => [1., 0.],
            2 => [0., 1.],
            3 => [1., 1.],
            4 => [0.5, 0.5],
            5 => [513. / 1024., 1. / 768.],
            _ => [sample() * 0.99, sample() * 0.99],
        };
        let mut worst: f64 = 0.;
        for a in [x, (x + 1e-11).min(1.)] {
            // Independent gold in bottom-left fractional space.
            let gold = [[a, 1. - y], [y, a], [1. - a, y], [1. - y, 1. - a]][k];
            let raw = [l + a * w, b + y * h];
            let normalized = page.point(raw).unwrap();
            let got = normalized.uv();
            let back = page.pdf(normalized);
            let restored = page.pdf(Point::try_from(gold).unwrap());
            for j in 0..2 {
                worst = worst
                    .max((got[j] - gold[j]).abs())
                    .max((back[j] - raw[j]).abs() / [w, h][j])
                    .max((restored[j] - raw[j]).abs() / [w, h][j]);
            }
        }
        errors[k].push(worst);
        if std::env::var_os("PDFX_RAW_ERRORS").is_some() {
            println!("error,{i},{},{worst:e}", k * 90);
        }
    }
    let all = errors.concat();
    for (k, mut e) in errors.into_iter().chain([all]).enumerate() {
        e.sort_by(f64::total_cmp);
        let n = e.len();
        println!(
            "{} n={n} p50={:e} p95={:e} max={:e}",
            ["0", "90", "180", "270", "all"][k],
            e[n / 2 - 1],
            e[n * 95 / 100 - 1],
            e[n - 1]
        );
        assert!(e[n - 1] <= 1e-9);
    }
}
