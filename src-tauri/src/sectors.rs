//! Sector times for every car.
//!
//! The game reports sectors cumulatively: its "sector 2" value is S1 + S2, and
//! S3 is never reported, only the lap time. A time of 0 or -1 means "none yet".
//! These helpers turn that into separate S1 / S2 / S3 values, with `None`
//! wherever a sector has no time.
//!
//! [`SectorTracker`] keeps every car's sectors lap by lap for the session.

use std::collections::HashMap;

use serde::Serialize;

use crate::model::{Snapshot, Source, Vehicle};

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

/// Fastest of two optional times.
fn faster(a: Option<f64>, b: Option<f64>) -> Option<f64> {
    match (a, b) {
        (Some(a), Some(b)) => Some(a.min(b)),
        _ => a.or(b),
    }
}

/// One completed lap of one car.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LapRow {
    pub car_id: i32,
    /// The car's completed-lap count after this lap.
    pub lap: i32,
    pub sectors: Sectors,
    pub lap_time: f64,
    /// The car was in the pit lane at some point on this lap (an in or out lap).
    pub pit: bool,
}

/// A car's best sectors this session, from every lap the tracker saw.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CarSectors {
    pub car_id: i32,
    pub driver: String,
    pub class: String,
    /// Laps recorded for this car.
    pub laps: usize,
    /// Fastest S1, S2 and S3, each from whichever lap it came from.
    pub best: Sectors,
    /// `best` added up: the lap the car could do with every sector at its best.
    pub theoretical_best: Option<f64>,
}

/// The fastest time in each sector within one class, and the car that set it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClassSectors {
    pub class: String,
    pub best: Sectors,
    pub holder: [Option<i32>; 3],
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SectorSummary {
    /// Changes whenever the history is cleared, so a viewer knows to start over.
    pub session: u64,
    pub cars: Vec<CarSectors>,
    pub classes: Vec<ClassSectors>,
}

/// What the tracker remembers about one car between frames.
#[derive(Debug, Clone)]
struct Car {
    driver: String,
    /// The entry's name, e.g. "#7 Toyota GR010". A different name under the
    /// same id is a different car (the game reuses ids when cars leave and join).
    vehicle: String,
    class: String,
    total_laps: i16,
    /// A lap was completed but its time hasn't arrived yet.
    pending: bool,
    /// The last lap time recorded, to spot the next one.
    last_lap: f64,
    /// In the pit lane at some point on the lap in progress.
    pit: bool,
    /// The same for the lap that's waiting for its time.
    pending_pit: bool,
    laps: usize,
    best: Sectors,
}

impl Car {
    fn new(v: &Vehicle) -> Self {
        Self {
            driver: v.driver.clone(),
            vehicle: v.vehicle.clone(),
            class: v.class.clone(),
            total_laps: v.total_laps,
            pending: false,
            // The lap the car already has when first seen isn't new.
            last_lap: v.last_lap,
            pit: v.in_pits,
            pending_pit: false,
            laps: 0,
            best: [None; 3],
        }
    }
}

/// Which session the history belongs to.
#[derive(Debug, Clone, PartialEq)]
struct SessionKey {
    source: Source,
    track: String,
    code: i32,
}

/// Every car's sector times, lap by lap, for the current session.
///
/// Fed every snapshot by the telemetry loop. A lap is recorded once the car's
/// completed-lap count goes up and a new lap time arrives (the game may
/// update the two a frame apart). Clears itself when the session changes or
/// restarts.
#[derive(Debug, Default)]
pub struct SectorTracker {
    key: Option<SessionKey>,
    session: u64,
    last_et: f64,
    cars: HashMap<i32, Car>,
    rows: Vec<LapRow>,
}

impl SectorTracker {
    pub fn update(&mut self, snap: &Snapshot) {
        let s = &snap.session;
        if !snap.connected || s.track.is_empty() {
            return;
        }
        let key = SessionKey { source: snap.source, track: s.track.clone(), code: s.code };
        // The session clock going back means a restart of the same session.
        let restarted = s.current_et + 1.0 < self.last_et;
        if self.key.as_ref() != Some(&key) || restarted {
            self.reset(key);
        }
        self.last_et = s.current_et;

        for v in &snap.vehicles {
            let car = self.cars.entry(v.id).or_insert_with(|| Car::new(v));
            if car.vehicle != v.vehicle {
                *car = Car::new(v);
            }
            // Driver swaps keep the car's history; rows belong to the car.
            car.driver.clone_from(&v.driver);
            car.class.clone_from(&v.class);
            car.pit |= v.in_pits;

            if v.total_laps > car.total_laps {
                car.total_laps = v.total_laps;
                car.pending = true;
                car.pending_pit = car.pit;
                car.pit = v.in_pits;
            } else if v.total_laps < car.total_laps {
                // Sent back (e.g. to the garage): start counting again.
                car.total_laps = v.total_laps;
                car.pending = false;
            }

            if car.pending && v.last_lap > 0.0 && v.last_lap != car.last_lap {
                car.pending = false;
                car.last_lap = v.last_lap;
                car.laps += 1;
                for (best, s) in car.best.iter_mut().zip(v.last_sectors) {
                    *best = faster(*best, s);
                }
                self.rows.push(LapRow {
                    car_id: v.id,
                    lap: i32::from(car.total_laps),
                    sectors: v.last_sectors,
                    lap_time: v.last_lap,
                    pit: car.pending_pit,
                });
            }
        }
    }

    fn reset(&mut self, key: SessionKey) {
        self.key = Some(key);
        self.session += 1;
        self.cars.clear();
        self.rows.clear();
    }

    /// Every lap recorded this session, oldest first.
    pub fn rows(&self) -> &[LapRow] {
        &self.rows
    }

    /// Laps recorded after the first `seen`, for sending only what's new.
    pub fn rows_since(&self, seen: usize) -> &[LapRow] {
        self.rows.get(seen..).unwrap_or_default()
    }

    /// Changes whenever the history is cleared.
    pub fn session(&self) -> u64 {
        self.session
    }

    /// Best sectors per car and per class.
    pub fn summary(&self) -> SectorSummary {
        let mut cars: Vec<CarSectors> = self
            .cars
            .iter()
            .filter(|(_, c)| c.laps > 0)
            .map(|(&id, c)| CarSectors {
                car_id: id,
                driver: c.driver.clone(),
                class: c.class.clone(),
                laps: c.laps,
                best: c.best,
                theoretical_best: c.best.iter().copied().sum(),
            })
            .collect();
        cars.sort_by_key(|c| c.car_id);

        let mut classes: Vec<ClassSectors> = Vec::new();
        for car in &cars {
            let i = match classes.iter().position(|c| c.class == car.class) {
                Some(i) => i,
                None => {
                    classes.push(ClassSectors { class: car.class.clone(), best: [None; 3], holder: [None; 3] });
                    classes.len() - 1
                }
            };
            let class = &mut classes[i];
            for s in 0..3 {
                if let Some(t) = car.best[s] {
                    if class.best[s].is_none_or(|b| t < b) {
                        class.best[s] = Some(t);
                        class.holder[s] = Some(car.car_id);
                    }
                }
            }
        }
        SectorSummary { session: self.session, cars, classes }
    }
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

    // ---- SectorTracker ----

    use crate::model::{Session, Snapshot, Source, Vehicle};

    /// A car between laps: `laps` completed, the last one in `lap` seconds
    /// split evenly into thirds.
    fn car(id: i32, class: &str, laps: i16, lap: f64) -> Vehicle {
        Vehicle {
            id,
            driver: format!("Driver {id}"),
            vehicle: format!("#{id} Car"),
            class: class.into(),
            total_laps: laps,
            last_lap: lap,
            last_sectors: if lap > 0.0 { [Some(lap * 0.3), Some(lap * 0.4), Some(lap * 0.3)] } else { [None; 3] },
            ..Default::default()
        }
    }

    fn frame(et: f64, vehicles: Vec<Vehicle>) -> Snapshot {
        Snapshot {
            source: Source::Lmu,
            connected: true,
            session: Session { track: "Spa".into(), code: 10, current_et: et, ..Default::default() },
            vehicles,
            ..Default::default()
        }
    }

    #[test]
    fn records_a_row_for_each_completed_lap() {
        let mut t = SectorTracker::default();
        t.update(&frame(1.0, vec![car(1, "GT3", 0, -1.0)]));
        t.update(&frame(100.0, vec![car(1, "GT3", 1, 100.0)]));
        t.update(&frame(101.0, vec![car(1, "GT3", 1, 100.0)])); // same lap again: no new row
        t.update(&frame(199.0, vec![car(1, "GT3", 2, 98.0)]));

        let laps: Vec<(i32, f64)> = t.rows().iter().map(|r| (r.lap, r.lap_time)).collect();
        assert_eq!(laps, [(1, 100.0), (2, 98.0)]);
        assert!(close(t.rows()[1].sectors[1], 98.0 * 0.4));
        assert_eq!(t.rows_since(1).len(), 1);
        assert_eq!(t.rows_since(5).len(), 0);
    }

    #[test]
    fn waits_for_the_lap_time_when_the_game_sends_it_a_frame_late() {
        let mut t = SectorTracker::default();
        t.update(&frame(1.0, vec![car(1, "GT3", 3, 101.0)]));
        // The lap count goes up first, the new time arrives a frame later.
        t.update(&frame(100.0, vec![car(1, "GT3", 4, 101.0)]));
        assert!(t.rows().is_empty());
        t.update(&frame(100.1, vec![car(1, "GT3", 4, 99.5)]));
        assert_eq!(t.rows().len(), 1);
        assert_eq!((t.rows()[0].lap, t.rows()[0].lap_time), (4, 99.5));
    }

    #[test]
    fn the_lap_a_car_already_has_when_first_seen_is_not_recorded() {
        let mut t = SectorTracker::default();
        t.update(&frame(500.0, vec![car(1, "GT3", 5, 100.0)]));
        t.update(&frame(501.0, vec![car(1, "GT3", 5, 100.0)]));
        assert!(t.rows().is_empty());
    }

    #[test]
    fn flags_in_and_out_laps() {
        let mut t = SectorTracker::default();
        t.update(&frame(1.0, vec![car(1, "GT3", 1, 100.0)]));
        // Lap 2: dives into the pits near the end (in lap).
        let mut pitting = car(1, "GT3", 1, 100.0);
        pitting.in_pits = true;
        t.update(&frame(190.0, vec![pitting]));
        // Crosses the line in the pit lane: lap 2 done, lap 3 (out lap) starts in the pits.
        let mut crossing = car(1, "GT3", 2, 130.0);
        crossing.in_pits = true;
        t.update(&frame(230.0, vec![crossing]));
        // Lap 3 finishes on track after leaving the pits.
        t.update(&frame(350.0, vec![car(1, "GT3", 3, 120.0)]));
        // Lap 4 is a normal lap.
        t.update(&frame(450.0, vec![car(1, "GT3", 4, 99.0)]));

        let pits: Vec<(i32, bool)> = t.rows().iter().map(|r| (r.lap, r.pit)).collect();
        assert_eq!(pits, [(2, true), (3, true), (4, false)]);
    }

    #[test]
    fn cars_can_join_and_leave_mid_session() {
        let mut t = SectorTracker::default();
        t.update(&frame(1.0, vec![car(1, "GT3", 0, -1.0)]));
        t.update(&frame(100.0, vec![car(1, "GT3", 1, 100.0)]));
        // Car 2 joins with laps already done; car 1 disconnects.
        t.update(&frame(150.0, vec![car(2, "GT3", 7, 105.0)]));
        t.update(&frame(255.0, vec![car(2, "GT3", 8, 104.0)]));
        let ids: Vec<i32> = t.rows().iter().map(|r| r.car_id).collect();
        assert_eq!(ids, [1, 2]);
        // Car 1's history stays after it leaves.
        assert_eq!(t.summary().cars.len(), 2);

        // A different entry reuses id 2: it starts fresh, without car 2's best.
        let mut newcomer = car(2, "GT3", 1, 120.0);
        newcomer.vehicle = "#99 Other".into();
        t.update(&frame(300.0, vec![newcomer.clone()]));
        newcomer.total_laps = 2;
        newcomer.last_lap = 118.0;
        newcomer.last_sectors = [Some(40.0), Some(40.0), Some(38.0)];
        t.update(&frame(420.0, vec![newcomer]));
        let two = t.summary().cars.into_iter().find(|c| c.car_id == 2).unwrap();
        assert_eq!(two.laps, 1);
        assert_eq!(two.best, [Some(40.0), Some(40.0), Some(38.0)]);
    }

    #[test]
    fn a_new_or_restarted_session_starts_a_new_history() {
        let mut t = SectorTracker::default();
        t.update(&frame(1.0, vec![car(1, "GT3", 0, -1.0)]));
        t.update(&frame(100.0, vec![car(1, "GT3", 1, 100.0)]));
        assert_eq!((t.rows().len(), t.session()), (1, 1));

        // Restart: the session clock goes back.
        t.update(&frame(2.0, vec![car(1, "GT3", 0, -1.0)]));
        assert_eq!((t.rows().len(), t.session()), (0, 2));

        // Practice -> qualifying: a different session code.
        let mut quali = frame(1.0, vec![car(1, "GT3", 0, -1.0)]);
        quali.session.code = 5;
        t.update(&quali);
        assert_eq!(t.session(), 3);

        // Leaving the game (not connected) keeps the history.
        t.update(&Snapshot::default());
        assert_eq!(t.session(), 3);
    }

    #[test]
    fn best_sectors_and_theoretical_best_mix_laps() {
        let mut t = SectorTracker::default();
        let lap = |laps: i16, lap_time: f64, sectors: [f64; 3]| {
            let mut v = car(1, "GT3", laps, lap_time);
            v.last_sectors = sectors.map(Some);
            v
        };
        t.update(&frame(1.0, vec![car(1, "GT3", 0, -1.0)]));
        t.update(&frame(100.0, vec![lap(1, 100.0, [30.0, 41.0, 29.0])]));
        t.update(&frame(200.0, vec![lap(2, 100.5, [31.0, 39.5, 30.0])]));

        let c = &t.summary().cars[0];
        // Best S1 from lap 1, best S2 from lap 2, best S3 from lap 1.
        assert_eq!(c.best, [Some(30.0), Some(39.5), Some(29.0)]);
        assert!(close(c.theoretical_best, 98.5));
        assert_eq!(c.laps, 2);
    }

    #[test]
    fn class_bests_name_the_fastest_car_in_each_sector() {
        let mut t = SectorTracker::default();
        let with = |id: i32, class: &str, sectors: [f64; 3]| {
            let mut v = car(id, class, 1, sectors.iter().sum());
            v.last_sectors = sectors.map(Some);
            v
        };
        t.update(&frame(1.0, vec![car(1, "GT3", 0, -1.0), car(2, "GT3", 0, -1.0), car(3, "Hypercar", 0, -1.0)]));
        t.update(&frame(
            100.0,
            vec![
                with(1, "GT3", [30.0, 40.0, 31.0]),
                with(2, "GT3", [30.5, 39.0, 30.5]),
                with(3, "Hypercar", [25.0, 33.0, 26.0]),
            ],
        ));
        let summary = t.summary();
        let gt3 = summary.classes.iter().find(|c| c.class == "GT3").unwrap();
        assert_eq!(gt3.best, [Some(30.0), Some(39.0), Some(30.5)]);
        assert_eq!(gt3.holder, [Some(1), Some(2), Some(2)]);
        // A faster class doesn't count against GT3.
        let hyper = summary.classes.iter().find(|c| c.class == "Hypercar").unwrap();
        assert_eq!(hyper.holder, [Some(3); 3]);
    }

    #[test]
    fn follows_the_whole_demo_field_for_five_laps() {
        let mut sim = crate::demo::DemoSim::new();
        let mut t = SectorTracker::default();
        let mut last = Snapshot::default();
        for _ in 0..(5.0 * 260.0 / 0.05) as usize {
            last = sim.step(0.05);
            t.update(&last);
        }
        let summary = t.summary();
        assert_eq!(summary.cars.len(), 21, "every car has recorded laps");
        for v in &last.vehicles {
            let c = summary.cars.iter().find(|c| c.car_id == v.id).unwrap();
            // Opponents start mid-lap, so their first crossing has no time: 3+ laps each.
            assert!(c.laps >= 3, "{}: only {} laps", v.driver, c.laps);
            let rows: Vec<&LapRow> = t.rows().iter().filter(|r| r.car_id == v.id).collect();
            assert_eq!(rows.len(), c.laps);
            // The newest row is the lap the car is showing as its last one.
            assert_eq!(rows.last().unwrap().lap_time, v.last_lap);
            // The theoretical best is never slower than the best real lap.
            assert!(c.theoretical_best.unwrap() <= v.best_lap + 1e-6, "{}", v.driver);
        }
        assert_eq!(summary.classes.len(), 4);
    }
}
