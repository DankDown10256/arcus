/// Chrome's preset zoom factors, which Arc and Cra step through.
const PRESETS: [f64; 17] = [0.25, 1.0 / 3.0, 0.5, 2.0 / 3.0, 0.75, 0.8, 0.9, 1.0, 1.1, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0, 4.0, 5.0];

/// The next factor in or out from `factor`, or None at either end.
pub fn next(factor: f64, zoom_in: bool) -> Option<f64> {
    if zoom_in {
        PRESETS.into_iter().find(|&preset| preset > factor + 0.001)
    } else {
        PRESETS.into_iter().rev().find(|&preset| preset < factor - 0.001)
    }
}

pub fn label(factor: f64) -> String {
    format!("{}%", (factor * 100.0).round() as i64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps() {
        assert_eq!(next(1.0, true), Some(1.1));
        assert_eq!(next(1.1, true), Some(1.25));
        assert_eq!(next(1.0, false), Some(0.9));
        assert_eq!(next(5.0, true), None);
        assert_eq!(next(0.25, false), None);
        assert_eq!(label(1.0 / 3.0), "33%");
    }
}
