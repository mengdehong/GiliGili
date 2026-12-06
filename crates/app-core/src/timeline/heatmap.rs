#[derive(Debug, PartialEq)]
pub struct Heatmap {
    interval: f64,
    points: Vec<f32>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct InvalidHeatmap;

impl Heatmap {
    pub fn normalize(interval: f64, values: Vec<f64>) -> Result<Option<Self>, InvalidHeatmap> {
        if !interval.is_finite() || interval < 0. {
            return Err(InvalidHeatmap);
        }
        if values.is_empty() {
            return Ok(None);
        }
        if interval == 0.
            || !(interval * values.len() as f64).is_finite()
            || values.iter().any(|value| !value.is_finite() || *value < 0.)
        {
            return Err(InvalidHeatmap);
        }

        let peak = values.iter().copied().fold(0., f64::max);
        if peak == 0. {
            return Ok(None);
        }
        const LOG_GAIN: f64 = 8.;
        let log_peak = LOG_GAIN.ln_1p();
        Ok(Some(Self {
            interval,
            points: values
                .into_iter()
                .map(|value| ((LOG_GAIN * (value / peak).sqrt()).ln_1p() / log_peak) as f32)
                .collect(),
        }))
    }

    pub fn interval(&self) -> f64 {
        self.interval
    }

    pub fn points(&self) -> &[f32] {
        &self.points
    }
}

#[cfg(test)]
mod tests {
    use super::{Heatmap, InvalidHeatmap};

    #[test]
    fn preserves_spacing_and_normalizes_values() {
        let heat = Heatmap::normalize(2.5, vec![0., 36., 18., 9.])
            .unwrap()
            .unwrap();
        assert_eq!(heat.interval(), 2.5);
        let [zero, peak, high, low] = *heat.points() else {
            unreachable!();
        };
        assert_eq!(zero, 0.);
        assert_eq!(peak, 1.);
        assert!(zero < low && low < high && high < peak);
    }

    #[test]
    fn keeps_peaks_distinct_and_quiet_samples_visible() {
        let mut samples = vec![66.; 69];
        samples[..3].copy_from_slice(&[6622., 13750., 1137.]);
        samples[10] = 165.;
        let heat = Heatmap::normalize(1., samples).unwrap().unwrap();

        let points = heat.points();
        assert_eq!(points[1], 1.);
        assert!(
            points[1] > points[0] && points[0] > points[2],
            "peaks collapsed: {:?}",
            &points[..3]
        );
        assert!(0.1 < points[3] && points[3] < points[10] && points[10] < points[2]);
    }

    #[test]
    fn preserves_nonzero_activity_in_sparse_series() {
        let mut samples = vec![0.; 20];
        samples[10] = 30.;
        let heat = Heatmap::normalize(1., samples).unwrap().unwrap();

        assert_eq!(heat.points()[9..12], [0., 1., 0.]);
    }

    #[test]
    fn distinguishes_no_data_from_invalid_samples() {
        assert_eq!(Heatmap::normalize(0., vec![]), Ok(None));
        assert_eq!(Heatmap::normalize(1., vec![0., 0.]), Ok(None));
        assert_eq!(Heatmap::normalize(0., vec![1.]), Err(InvalidHeatmap));
        assert_eq!(Heatmap::normalize(f64::NAN, vec![]), Err(InvalidHeatmap));
        assert_eq!(Heatmap::normalize(1., vec![-1., 1.]), Err(InvalidHeatmap));
        assert_eq!(
            Heatmap::normalize(1., vec![f64::INFINITY]),
            Err(InvalidHeatmap)
        );
    }
}
