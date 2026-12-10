//! Sector times for every car.
//!
//! The game reports sectors cumulatively: its "sector 2" value is S1 + S2, and
//! S3 is never reported, only the lap time. A time of 0 or -1 means "none yet".
//! These helpers turn that into separate S1 / S2 / S3 values, with `None`
//! wherever a sector has no time.

/// S1, S2, S3 in seconds; `None` where there is no time.
pub type Sectors = [Option<f64>; 3];

/// A usable time: positive and finite. The game uses 0 and -1 for "none".
fn time(x: f64) -> Option<f64> {
    (x.is_finite() && x > 0.0).then_some(x)
}

/// Splits one lap's cumulative values into S1, S2 and S3.
///
/// `s1` is the time at the first split, `s1_s2` the time at the second split
/// (S1 + S2), and `lap` the full lap time.
pub fn split(s1: f64, s1_s2: f64, lap: f64) -> Sectors {
    let (s1, s1_s2, lap) = (time(s1), time(s1_s2), time(lap));
    [
        s1,
        s1.zip(s1_s2).and_then(|(a, b)| time(b - a)),
        s1_s2.zip(lap).and_then(|(b, l)| time(l - b)),
    ]
}

/// Sectors already completed on the lap in progress. S3 is never known here,
/// because completing S3 completes the lap.
///
/// `sector` is where the car is now (1, 2 or 3). The game can keep the previous
/// lap's values for a moment after the car crosses the line, so a sector only
/// counts once the car is past it.
pub fn current(cur_s1: f64, cur_s1_s2: f64, sector: u8) -> Sectors {
    let [s1, s2, _] = split(cur_s1, cur_s1_s2, 0.0);
    [s1.filter(|_| sector >= 2), s2.filter(|_| sector >= 3), None]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: Option<f64>, b: f64) -> bool {
        a.is_some_and(|a| (a - b).abs() < 1e-9)
    }

    #[test]
    fn splits_cumulative_times_into_three_sectors() {
        // S1 30.5 s, S2 40.25 s, S3 29.0 s: the game reports 30.5, 70.75 and 99.75.
        let [s1, s2, s3] = split(30.5, 70.75, 99.75);
        assert!(close(s1, 30.5));
        assert!(close(s2, 40.25));
        assert!(close(s3, 29.0));
    }

    #[test]
    fn missing_values_give_no_time_instead_of_nonsense() {
        // No lap yet: the game reports -1 everywhere.
        assert_eq!(split(-1.0, -1.0, -1.0), [None, None, None]);
        // S1 known, the rest not yet.
        assert_eq!(split(30.0, 0.0, 0.0), [Some(30.0), None, None]);
        // A lap time without splits (e.g. a lap that started in the pits).
        assert_eq!(split(0.0, 0.0, 100.0), [None, None, None]);
        // Not-a-number never leaks through.
        assert_eq!(split(f64::NAN, 70.0, 100.0), [None, None, Some(30.0)]);
    }

    #[test]
    fn inconsistent_values_are_dropped() {
        // A second split before the first one cannot be a real S2.
        let [_, s2, _] = split(40.0, 35.0, 100.0);
        assert_eq!(s2, None);
        // A lap shorter than its second split cannot give a real S3.
        let [_, _, s3] = split(30.0, 70.0, 60.0);
        assert_eq!(s3, None);
    }

    #[test]
    fn current_lap_only_shows_sectors_the_car_has_passed() {
        // Left over from the last lap while the car is back in S1: hidden.
        assert_eq!(current(30.0, 70.0, 1), [None, None, None]);
        // In S2: only S1 is done.
        assert_eq!(current(30.0, -1.0, 2), [Some(30.0), None, None]);
        // In S3: S1 and S2 are done, S3 is never known before the lap ends.
        let [s1, s2, s3] = current(30.0, 70.0, 3);
        assert!(close(s1, 30.0));
        assert!(close(s2, 40.0));
        assert_eq!(s3, None);
    }
}
