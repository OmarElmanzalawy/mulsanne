//! Synthetic data source: a car lapping Le Mans with a multi-class
//! field. Used for layout editing and development without the game.

use std::f64::consts::TAU;

use crate::lmu::assign_class_places;
use crate::model::{DriverKind, Penalty, PenaltyKind, Player, Session, SessionKind, Snapshot, Source, Vehicle, Weather, Wheel};
use crate::sectors;

const TRACK_POINTS: usize = 2400;
const MAX_LAT_ACCEL: f64 = 20.0;
const MAX_ACCEL: f64 = 5.0;
const MAX_DECEL: f64 = 28.0;
const SESSION_LENGTH: f64 = 60.0 * 60.0;
const TRACK_LENGTH: f64 = 13_626.0;
/// Roughly what the constants above lap in.
const LAP_ESTIMATE: f64 = 205.0;
/// Rounds the outline's corners; in track points, on each side.
const SMOOTH_RADIUS: usize = 6;

/// Not the game's own "Circuit de la Sarthe", so demo laps stay out of real personal bests.
pub const TRACK_NAME: &str = "Le Mans (Demo)";

/// The `le-mans` outline from `src/lib/tracks/outlines.ts` (see its CREDITS.md),
/// in driving order from the start line. North is towards smaller y.
const OUTLINE: [(f64, f64); 51] = [
    (0.15, 23.4), (0.3, 18.8), (0.9, 15.6), (1.8, 13.3), (4.9, 11.1), (4.9, 9.7),
    (7.7, 7.9), (9.3, 6.0), (10.7, 5.4), (13.3, 5.1), (13.9, 4.5), (14.6, 2.3),
    (16.6, 1.0), (19.5, 0.0), (23.3, 2.8), (27.6, 9.7), (35.6, 34.6), (35.2, 36.4),
    (36.6, 37.8), (37.3, 39.7), (46.7, 68.9), (48.1, 70.1), (47.8, 72.2), (49.2, 77.5),
    (50.4, 96.8), (49.7, 99.7), (49.3, 100.0), (36.7, 96.5), (27.1, 91.7), (21.5, 87.6),
    (18.2, 84.9), (16.8, 81.6), (11.1, 83.3), (8.5, 72.7), (4.9, 65.3), (2.2, 60.9),
    (2.4, 59.1), (4.3, 56.8), (4.7, 55.7), (4.4, 52.6), (2.6, 50.6), (2.1, 49.1),
    (2.4, 47.8), (4.0, 46.1), (4.3, 45.0), (3.8, 41.4), (4.0, 38.7), (1.9, 31.1),
    (1.0, 30.2), (0.7, 28.6), (0.0, 28.0),
];

struct Track {
    x: Vec<f64>,
    z: Vec<f64>,
    dist: Vec<f64>,
    curvature: Vec<f64>,
    speed: Vec<f64>,
    length: f64,
}

impl Track {
    fn generate() -> Self {
        let (mut x, mut z) = resample_outline();
        for _ in 0..2 {
            x = smooth(&x);
            z = smooth(&z);
        }
        let perimeter = (0..x.len()).map(|i| {
            let j = (i + 1) % x.len();
            (x[j] - x[i]).hypot(z[j] - z[i])
        });
        let scale = TRACK_LENGTH / perimeter.sum::<f64>();
        x.iter_mut().chain(z.iter_mut()).for_each(|v| *v *= scale);
        let n = TRACK_POINTS;
        let mut dist = vec![0.0; n];
        for i in 1..n {
            dist[i] = dist[i - 1] + (x[i] - x[i - 1]).hypot(z[i] - z[i - 1]);
        }
        let length = dist[n - 1] + (x[0] - x[n - 1]).hypot(z[0] - z[n - 1]);

        // Signed curvature from the turning angle between neighbouring segments.
        let mut curvature = vec![0.0; n];
        for i in 0..n {
            let (p, c, q) = ((i + n - 3) % n, i, (i + 3) % n);
            let a1 = (z[c] - z[p]).atan2(x[c] - x[p]);
            let a2 = (z[q] - z[c]).atan2(x[q] - x[c]);
            let mut da = a2 - a1;
            while da > std::f64::consts::PI {
                da -= TAU;
            }
            while da < -std::f64::consts::PI {
                da += TAU;
            }
            let ds = (x[q] - x[p]).hypot(z[q] - z[p]) / 2.0;
            curvature[i] = da / ds.max(1e-3);
        }

        // Grip-limited speed, then acceleration/braking limits both ways around the loop.
        let mut speed: Vec<f64> = curvature.iter().map(|k| (MAX_LAT_ACCEL / k.abs().max(1e-4)).sqrt().min(88.0)).collect();
        for _ in 0..2 {
            for i in 0..n {
                let j = (i + 1) % n;
                let ds = if j == 0 { length - dist[i] } else { dist[j] - dist[i] };
                speed[j] = speed[j].min((speed[i] * speed[i] + 2.0 * MAX_ACCEL * ds).sqrt());
            }
            for i in (0..n).rev() {
                let j = (i + 1) % n;
                let ds = if j == 0 { length - dist[i] } else { dist[j] - dist[i] };
                speed[i] = speed[i].min((speed[j] * speed[j] + 2.0 * MAX_DECEL * ds).sqrt());
            }
        }

        Self { x, z, dist, curvature, speed, length }
    }

    fn index_at(&self, d: f64) -> usize {
        let d = d.rem_euclid(self.length);
        self.dist.partition_point(|&x| x <= d).saturating_sub(1)
    }

    fn sample(&self, d: f64) -> (f64, f64, f64, f64) {
        let i = self.index_at(d);
        (self.x[i], self.z[i], self.speed[i], self.curvature[i])
    }
}

/// Evenly spaced points around the outline, as world (x, z): screen is (x, -z).
fn resample_outline() -> (Vec<f64>, Vec<f64>) {
    let n = OUTLINE.len();
    let segment = |i: usize| {
        let ((ax, ay), (bx, by)) = (OUTLINE[i], OUTLINE[(i + 1) % n]);
        (bx - ax).hypot(by - ay)
    };
    let perimeter: f64 = (0..n).map(segment).sum();
    let (mut x, mut z) = (Vec::with_capacity(TRACK_POINTS), Vec::with_capacity(TRACK_POINTS));
    let (mut seg, mut seg_start) = (0, 0.0);
    for i in 0..TRACK_POINTS {
        let at = i as f64 / TRACK_POINTS as f64 * perimeter;
        while seg_start + segment(seg) < at {
            seg_start += segment(seg);
            seg += 1;
        }
        let f = (at - seg_start) / segment(seg);
        let ((ax, ay), (bx, by)) = (OUTLINE[seg], OUTLINE[(seg + 1) % n]);
        x.push(ax + (bx - ax) * f);
        z.push(-(ay + (by - ay) * f));
    }
    (x, z)
}

/// Moving average around the closed loop.
fn smooth(values: &[f64]) -> Vec<f64> {
    let n = values.len();
    (0..n)
        .map(|i| (0..=2 * SMOOTH_RADIUS).map(|k| values[(i + n + k - SMOOTH_RADIUS) % n]).sum::<f64>() / (2 * SMOOTH_RADIUS + 1) as f64)
        .collect()
}

/// Times a car's sectors the way the game reports them: cumulative (the
/// second split is S1 + S2), with -1 for "not yet". The demo then goes through
/// the same `sectors` helpers as real game data.
struct SplitClock {
    /// Time into the lap at the first and second split of the lap in progress.
    cur: [f64; 2],
    /// First split, second split, lap time of the last completed lap.
    last: [f64; 3],
    /// The same for the best lap.
    best: [f64; 3],
    /// False until the car starts a lap at the line: a car that starts
    /// partway round has no real split times on its first lap.
    running: bool,
}

impl SplitClock {
    fn new(running: bool) -> Self {
        Self { cur: [-1.0; 2], last: [-1.0; 3], best: [-1.0; 3], running }
    }

    /// Records a split the first time the car is past it on this lap.
    fn pass(&mut self, lap_dist: f64, len: f64, into_lap: f64) {
        if !self.running {
            return;
        }
        for (i, at) in [len / 3.0, len * 2.0 / 3.0].into_iter().enumerate() {
            if self.cur[i] < 0.0 && lap_dist >= at {
                self.cur[i] = into_lap;
            }
        }
    }

    /// Ends the lap. `lap` is `None` for a lap without a time (the first,
    /// partial one); `counts` is false for a lap that can't be a best.
    fn finish(&mut self, lap: Option<f64>, counts: bool) {
        if let (Some(lap), [s1, s2]) = (lap, self.cur) {
            if s1 > 0.0 && s2 > 0.0 {
                self.last = [s1, s2, lap];
                if counts && (self.best[2] <= 0.0 || lap < self.best[2]) {
                    self.best = self.last;
                }
            }
        }
        self.cur = [-1.0; 2];
        self.running = true;
    }

    /// Fills the vehicle's sector fields. Call after `sector` is set.
    fn apply(&self, v: &mut Vehicle) {
        let ([c1, c2], [l1, l2, lap], [b1, b2, best]) = (self.cur, self.last, self.best);
        (v.cur_s1, v.cur_s2, v.last_s1, v.last_s2) = (c1, c2, l1, l2);
        v.last_sectors = sectors::split(l1, l2, lap);
        v.best_lap_sectors = sectors::split(b1, b2, best);
        v.current_sectors = sectors::current(c1, c2, v.sector);
    }
}

/// xorshift64*: a small, repeatable random number in 0..1.
fn next_rand(seed: &mut u64) -> f64 {
    *seed ^= *seed >> 12;
    *seed ^= *seed << 25;
    *seed ^= *seed >> 27;
    (seed.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 11) as f64 / (1u64 << 53) as f64
}

struct Opponent {
    id: i32,
    driver: String,
    vehicle: String,
    class: &'static str,
    pace: f64,
    /// Pace in each sector this lap, around 1, so sector times differ lap to lap.
    sector_pace: [f64; 3],
    progress: f64,
    laps: i32,
    best: f64,
    last: f64,
    lap_start: f64,
    pitstops: i16,
    clock: SplitClock,
    /// The game's `mControl`: 1 local AI, 2 another computer.
    control: i8,
    steam_id: u64,
}

pub struct DemoSim {
    track: Track,
    time: f64,
    progress: f64,
    lap_start: f64,
    lap_number: i32,
    lap_variation: f64,
    fuel: f64,
    ve: f64,
    /// Remaining tread per wheel, FL, FR, RL, RR.
    wear: [f64; 4],
    best: f64,
    last: f64,
    prev_speed: f64,
    invalid: bool,
    opponents: Vec<Opponent>,
    seed: u64,
    /// Separate from `seed`, so the opponents' randomness leaves the player's laps unchanged.
    opponent_seed: u64,
    clock: SplitClock,
}

impl DemoSim {
    pub fn new() -> Self {
        let classes = [("Hypercar", 1.0), ("LMP2", 0.93), ("LMP3", 0.88), ("LMGT3", 0.85)];
        // A Le Mans grid: WEC regulars in their own cars, and Le Mans legends
        // having a go in LMP3. The player is Kubica in the #83 Ferrari.
        let roster = [
            ("K. Kobayashi", 7, "Toyota GR010"),
            ("K. Estre", 6, "Porsche 963"),
            ("A. Pier Guidi", 51, "Ferrari 499P"),
            ("E. Bamber", 38, "Cadillac V-Series.R"),
            ("S. van der Linde", 20, "BMW M Hybrid V8"),
            ("O. Jarvis", 22, "Oreca 07"),
            ("P. Fittipaldi", 28, "Oreca 07"),
            ("F. Albuquerque", 23, "Oreca 07"),
            ("B. Hanley", 10, "Oreca 07"),
            ("D. Heinemeier Hansson", 34, "Oreca 07"),
            ("J. Ickx", 11, "Ligier JS P325"),
            ("T. Kristensen", 15, "Duqueine D09"),
            ("D. Bell", 17, "Ginetta G61-LT-P3 Evo"),
            ("H. Pescarolo", 9, "ADESS AD25"),
            ("E. Pirro", 5, "Ligier JS P325"),
            ("V. Rossi", 46, "BMW M4 GT3"),
            ("R. Lietz", 92, "Porsche 911 GT3 R"),
            ("A. Rovera", 21, "Ferrari 296 GT3"),
            ("B. Keating", 33, "Corvette Z06 GT3.R"),
            ("I. James", 27, "Aston Martin Vantage"),
        ];
        let track = Track::generate();
        let mut opponents = Vec::new();
        for (i, &(name, number, car)) in roster.iter().enumerate() {
            let class_idx = i * classes.len() / roster.len();
            let (class, pace) = classes[class_idx];
            let pace = pace * (0.985 + (i as f64 * 0.37).sin().abs() * 0.025);
            // A mixed field: every third car is another player, the last one an
            // online car the game gave no Steam account for, the rest AI.
            let (control, steam_id) = match i {
                _ if i == roster.len() - 1 => (2, 0),
                _ if i % 3 == 0 => (2, 76_561_198_000_000_000 + i as u64),
                _ => (1, 0),
            };
            opponents.push(Opponent {
                id: i as i32 + 2,
                driver: name.to_string(),
                vehicle: format!("#{number} {car}"),
                class,
                pace,
                sector_pace: [1.0; 3],
                progress: track.length * (1.0 - i as f64 / roster.len() as f64) * 0.97,
                laps: 0,
                best: 0.0,
                last: 0.0,
                lap_start: 0.0,
                pitstops: 0,
                clock: SplitClock::new(false),
                control,
                steam_id,
            });
        }
        Self {
            track,
            time: 0.0,
            progress: 0.0,
            lap_start: 0.0,
            lap_number: 0,
            lap_variation: 1.0,
            fuel: 70.0,
            ve: 1.0,
            wear: [1.0; 4],
            best: 0.0,
            last: 0.0,
            prev_speed: 0.0,
            invalid: false,
            opponents,
            seed: 0x9E37_79B9_7F4A_7C15,
            opponent_seed: 0x2545_F491_4F6C_DD1D,
            // The player starts at the line, so its first lap is timed.
            clock: SplitClock::new(true),
        }
    }

    fn rand(&mut self) -> f64 {
        next_rand(&mut self.seed)
    }

    pub fn step(&mut self, dt: f64) -> Snapshot {
        self.time += dt;
        let len = self.track.length;

        // Player
        let (x, z, target, curvature) = self.track.sample(self.progress);
        let speed = target * self.lap_variation;
        self.progress += speed * dt;
        let accel = (speed - self.prev_speed) / dt.max(1e-3);
        self.prev_speed = speed;
        let throttle = if accel > 0.5 { 1.0 } else if accel > -0.5 { 0.55 + 0.3 * (speed / 88.0) } else { 0.0 };
        let brake = if accel < -2.0 { (-accel / MAX_DECEL).clamp(0.05, 1.0) } else { 0.0 };
        self.fuel = (self.fuel - throttle * dt * 0.034).max(0.0);
        self.ve = (self.ve - throttle * dt * 0.0005).max(0.0);
        // Fronts wear faster than rears, and more under power.
        for (w, rate) in self.wear.iter_mut().zip([1.15, 1.0, 0.8, 0.7]) {
            *w = (*w - dt * 0.0002 * rate * (0.6 + throttle * 0.6)).max(0.0);
        }

        if self.progress >= len {
            self.progress -= len;
            self.last = self.time - self.lap_start;
            if !self.invalid && (self.best == 0.0 || self.last < self.best) {
                self.best = self.last;
            }
            self.clock.finish(Some(self.last), !self.invalid);
            self.lap_start = self.time;
            self.lap_number += 1;
            self.lap_variation = 0.985 + self.rand() * 0.03;
            self.invalid = self.rand() < 0.15;
            if self.fuel < 8.0 {
                self.fuel = 70.0;
                self.ve = 1.0;
                self.wear = [1.0; 4];
            }
        }
        self.clock.pass(self.progress, len, self.time - self.lap_start);

        let gear = ((speed / 88.0) * 7.0).ceil().clamp(1.0, 7.0) as i32;
        let gear_low = (gear - 1) as f64 * 88.0 / 7.0;
        let rpm = 4500.0 + (speed - gear_low) / (88.0 / 7.0) * 4000.0;
        let steering = (curvature * 18.0).clamp(-1.0, 1.0);

        let tyre = |base: f64, offset: f64, wear: f64| -> Wheel {
            let t = base + offset + (self.time * 0.3 + offset).sin() * 3.0;
            Wheel {
                surface_temp: [t + 4.0, t, t - 3.0],
                inner_temp: [t + 6.0, t + 2.0, t - 1.0],
                carcass_temp: t - 5.0,
                optimal_temp: 90.0,
                pressure: 168.0 + offset * 0.2,
                wear,
                compound: "Medium".into(),
                brake_temp: 350.0 + brake * 400.0 + offset,
                ride_height: 0.05,
                ..Default::default()
            }
        };

        let player = Player {
            id: 1,
            vehicle_name: "#83 AF Corse".into(),
            vehicle_model: "Ferrari 499P".into(),
            veh_file: "83_26_AFCO45368276".into(),
            vehicle_class: "Hypercar".into(),
            elapsed_time: self.time,
            lap_number: self.lap_number,
            lap_start_et: self.lap_start,
            lap_dist: self.progress,
            sector: if self.progress < len / 3.0 { 1 } else if self.progress < len * 2.0 / 3.0 { 2 } else { 3 },
            in_pits: false,
            speed,
            gear,
            max_gears: 7,
            rpm,
            max_rpm: 8800.0,
            throttle,
            brake,
            clutch: 0.0,
            steering,
            raw_throttle: throttle,
            raw_brake: brake,
            raw_steering: steering,
            steering_range_deg: 540.0,
            g_lat: speed * speed * curvature / 9.81,
            g_long: accel / 9.81,
            pos: [x, 0.0, z],
            yaw: 0.0,
            fuel: self.fuel,
            fuel_capacity: 75.0,
            virtual_energy: self.ve,
            battery: 0.5 + 0.3 * (self.time * 0.2).sin(),
            regen_kw: brake * 200.0,
            electric_motor_state: if brake > 0.0 { 3 } else { 2 },
            water_temp: 88.0,
            oil_temp: 102.0,
            turbo_boost: 0.0,
            delta_best: if self.best > 0.0 { (self.lap_variation - 1.0) * LAP_ESTIMATE * self.progress / len } else { 0.0 },
            lap_invalidated: self.invalid && self.progress > len * 0.4,
            track_limits_steps: 0,
            track_limits_steps_per_penalty: 20,
            track_limits_steps_per_point: 4,
            lift_and_coast: 0.0,
            tc: 4,
            tc_max: 11,
            tc_slip: 3,
            tc_cut: 2,
            abs: 0,
            abs_max: 0,
            tc_active: throttle > 0.9 && speed < 40.0,
            abs_active: false,
            motor_map: 2,
            motor_map_max: 5,
            migration: 3,
            front_arb: 3,
            rear_arb: 2,
            brake_bias_front: 0.565,
            speed_limiter: false,
            headlights: false,
            wipers: 0,
            ignition: 1,
            anti_stall: false,
            ffb: (steering * 1.6).clamp(-1.0, 1.0),
            overheating: false,
            detached: false,
            dents: [0, 0, 1, 0, 0, 0, 0, 2],
            damage: Some(crate::model::Damage {
                aero: 0.08,
                suspension: [0.0, 0.12, 0.0, 0.0],
            }),
            last_impact_magnitude: 0.0,
            last_impact_et: 0.0,
            gap_ahead: 1.8,
            gap_behind: 2.4,
            front_compound: "Medium".into(),
            rear_compound: "Medium".into(),
            wheels: [
                tyre(82.0, 0.0, self.wear[0]),
                tyre(82.0, 4.0, self.wear[1]),
                tyre(85.0, 2.0, self.wear[2]),
                tyre(85.0, 6.0, self.wear[3]),
            ],
        };

        // Opponents
        for o in &mut self.opponents {
            let (_, _, target, _) = self.track.sample(o.progress);
            let sector = ((o.progress.rem_euclid(len) / len * 3.0) as usize).min(2);
            o.progress += target * o.pace * o.sector_pace[sector] * dt;
            let laps = (o.progress / len).floor() as i32;
            if laps > o.laps {
                // The first crossing ends a partial lap, so no time for it.
                let timed = o.laps > 0;
                if timed {
                    let lap = self.time - o.lap_start;
                    o.last = lap;
                    if o.best == 0.0 || lap < o.best {
                        o.best = lap;
                    }
                }
                o.clock.finish(timed.then_some(o.last), true);
                o.laps = laps;
                o.lap_start = self.time;
                // Up to ±0.6% per sector, new every lap.
                o.sector_pace = std::array::from_fn(|_| 0.994 + next_rand(&mut self.opponent_seed) * 0.012);
            }
            o.clock.pass(o.progress.rem_euclid(len), len, self.time - o.lap_start);
        }

        let player_total = self.lap_number as f64 * len + self.progress;
        let mut vehicles: Vec<Vehicle> = Vec::with_capacity(self.opponents.len() + 1);
        let mut me = Vehicle {
            id: 1,
            driver: "R. Kubica".into(),
            vehicle: player.vehicle_name.clone(),
            team: "AF Corse".into(),
            class: "Hypercar".into(),
            is_player: true,
            total_laps: self.lap_number as i16,
            lap_dist: self.progress,
            sector: player.sector as u8,
            best_lap: self.best,
            last_lap: self.last,
            time_into_lap: self.time - self.lap_start,
            estimated_lap_time: if self.best > 0.0 { self.best } else { LAP_ESTIMATE },
            speed,
            pos: [x, 0.0, z],
            fuel_fraction: self.fuel / 75.0,
            number: "83".into(),
            model: "Ferrari 499P".into(),
            tyre_compounds: std::array::from_fn(|_| "Medium".into()),
            tyre_wear: Some(self.wear.iter().sum::<f64>() / 4.0),
            virtual_energy: Some(self.ve),
            control: 0,
            driver_kind: DriverKind::from_scoring(true, 0, 0),
            ..Default::default()
        };
        self.clock.apply(&mut me);
        vehicles.push(me);
        for o in &self.opponents {
            let (ox, oz, target, _) = self.track.sample(o.progress);
            let lap_dist = o.progress.rem_euclid(len);
            let mut v = Vehicle {
                id: o.id,
                driver: o.driver.clone(),
                vehicle: o.vehicle.clone(),
                team: o.vehicle.split_once(' ').map(|(_, t)| t.to_string()).unwrap_or_default(),
                class: o.class.into(),
                total_laps: (o.progress / len).floor() as i16,
                lap_dist,
                sector: if lap_dist < len / 3.0 { 1 } else if lap_dist < len * 2.0 / 3.0 { 2 } else { 3 },
                best_lap: o.best,
                last_lap: o.last,
                time_into_lap: self.time - o.lap_start,
                estimated_lap_time: LAP_ESTIMATE / o.pace,
                num_pitstops: o.pitstops,
                // A few cars carry an unserved penalty so the badges show up in the demo.
                num_penalties: if o.id % 6 == 3 { 1 } else { 0 },
                penalties: match o.id % 12 {
                    3 => vec![Penalty { kind: PenaltyKind::StopGo, seconds: 10, reason: "Speeding In Pitlane".into() }],
                    9 => vec![Penalty { kind: PenaltyKind::DriveThrough, seconds: 0, reason: "Track Limits".into() }],
                    _ => Vec::new(),
                },
                speed: target * o.pace,
                pos: [ox, 0.0, oz],
                fuel_fraction: 0.6,
                number: crate::lmu::car_number(&o.vehicle),
                model: o.vehicle.split_once(' ').map(|(_, m)| m.to_string()).unwrap_or_default(),
                // Every fifth car runs a harder front axle so mixed sets show up in the demo.
                tyre_compounds: std::array::from_fn(|i| {
                    let base = ["Soft", "Medium", "Hard"][o.id as usize % 3];
                    if o.id % 5 == 0 && i < 2 { "Hard".into() } else { base.into() }
                }),
                tyre_wear: Some((1.0 - self.time * 0.00003 * (1.0 + (o.id % 4) as f64 * 0.3)).max(0.0)),
                // ~8% per lap, refilled when it runs out.
                virtual_energy: Some(1.0 - (o.progress / len * 0.08 + (o.id % 7) as f64 * 0.11).rem_euclid(0.95)),
                control: o.control,
                steam_id: o.steam_id,
                driver_kind: DriverKind::from_scoring(false, o.control, o.steam_id),
                ..Default::default()
            };
            o.clock.apply(&mut v);
            vehicles.push(v);
        }

        // Order by total distance and derive gaps from an average speed.
        let totals: Vec<f64> = vehicles
            .iter()
            .map(|v| if v.is_player { player_total } else { v.total_laps as f64 * len + v.lap_dist })
            .collect();
        let mut order: Vec<usize> = (0..vehicles.len()).collect();
        order.sort_by(|&a, &b| totals[b].total_cmp(&totals[a]));
        let avg_speed = len / 110.0;
        let leader_total = totals[order[0]];
        for (place, &i) in order.iter().enumerate() {
            let v = &mut vehicles[i];
            v.place = place as u8 + 1;
            let behind = leader_total - totals[i];
            v.laps_behind_leader = (behind / len).floor() as i32;
            v.time_behind_leader = behind / avg_speed;
            if place > 0 {
                let prev = totals[order[place - 1]];
                v.time_behind_next = (prev - totals[i]) / avg_speed;
                v.laps_behind_next = ((prev - totals[i]) / len).floor() as i32;
            }
        }
        assign_class_places(&mut vehicles);

        let remaining = (SESSION_LENGTH - self.time).max(0.0);
        Snapshot {
            source: Source::Demo,
            connected: true,
            in_realtime: true,
            frame: 0,
            game_version: 0,
            session: Session {
                track: TRACK_NAME.into(),
                track_length: len,
                code: 1,
                kind: SessionKind::Practice,
                phase: 5,
                current_et: self.time,
                end_et: SESSION_LENGTH,
                time_remaining: remaining,
                max_laps: i32::MAX,
                time_of_day: 16.0 * 3600.0 + self.time, // the Le Mans start time
                yellow_flag_state: 0,
                sector_yellow: [false; 3],
                sector_flags_raw: [11; 3],
                start_light: 0,
                num_red_lights: 0,
                player_name: "Robert Kubica".into(),
                weather: Weather {
                    ambient_temp: 24.0,
                    track_temp: 36.0,
                    raining: 0.0,
                    dark_cloud: 0.2,
                    cloud_coverage: 2,
                    wind_speed: 3.5,
                    wind_direction: 0.8,
                    min_wetness: 0.0,
                    max_wetness: 0.0,
                    avg_wetness: 0.0,
                    grip_level: 3,
                },
            },
            player: Some(player),
            vehicles,
            timing: Default::default(),
            strategy: Default::default(),
        }
    }
}


#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::{HashMap, HashSet};

    const DT: f64 = 0.05;

    /// Runs the demo for `secs` of simulated time, returning every frame.
    fn run(secs: f64) -> Vec<Snapshot> {
        let mut sim = DemoSim::new();
        (0..(secs / DT) as usize).map(|_| sim.step(DT)).collect()
    }

    fn all(s: &[Option<f64>; 3]) -> Option<[f64; 3]> {
        Some([s[0]?, s[1]?, s[2]?])
    }

    #[test]
    fn every_car_gets_believable_sector_times() {
        // Six laps of the slowest class.
        let last = run(6.0 * 260.0).pop().unwrap();
        assert_eq!(last.vehicles.len(), 21);
        for v in &last.vehicles {
            let [s1, s2, s3] = all(&v.last_sectors).unwrap_or_else(|| panic!("{} has no last sectors", v.driver));
            assert!((s1 + s2 + s3 - v.last_lap).abs() < 1e-6, "{}: sectors don't add up to the lap", v.driver);
            // Each sector is a third of the track, so roughly a third of the lap.
            for s in [s1, s2, s3] {
                assert!(s > v.last_lap * 0.15 && s < v.last_lap * 0.55, "{}: odd sector {s} of {}", v.driver, v.last_lap);
            }
            let best = all(&v.best_lap_sectors).unwrap_or_else(|| panic!("{} has no best lap sectors", v.driver));
            assert!((best.iter().sum::<f64>() - v.best_lap).abs() < 1e-6, "{}: best sectors vs best lap", v.driver);
        }
    }

    #[test]
    fn sector_times_change_from_lap_to_lap() {
        // Every distinct S2 time each opponent set over six laps.
        let mut seen: HashMap<i32, HashSet<u64>> = HashMap::new();
        for snap in run(6.0 * 260.0) {
            for v in snap.vehicles.iter().filter(|v| !v.is_player) {
                if let Some(s2) = v.last_sectors[1] {
                    seen.entry(v.id).or_default().insert(s2.to_bits());
                }
            }
        }
        assert_eq!(seen.len(), 20);
        for (id, times) in seen {
            assert!(times.len() >= 3, "car {id} set the same S2 almost every lap");
        }
    }

    #[test]
    fn current_lap_shows_only_finished_sectors() {
        let frames = run(3.0 * 260.0);
        let (mut in_s2, mut in_s3) = (0, 0);
        for v in frames.iter().flat_map(|s| &s.vehicles).filter(|v| v.last_lap > 0.0) {
            match v.sector {
                1 => assert_eq!(v.current_sectors, [None, None, None], "{} in S1", v.driver),
                2 => {
                    in_s2 += 1;
                    assert!(v.current_sectors[0].is_some() && v.current_sectors[1].is_none(), "{} in S2", v.driver);
                }
                _ => {
                    in_s3 += 1;
                    assert!(v.current_sectors[0].is_some() && v.current_sectors[1].is_some(), "{} in S3", v.driver);
                }
            }
            assert_eq!(v.current_sectors[2], None);
        }
        assert!(in_s2 > 0 && in_s3 > 0);
    }

    #[test]
    fn the_field_mixes_you_ai_humans_and_unknown_cars() {
        let snap = DemoSim::new().step(DT);
        let count = |kind| snap.vehicles.iter().filter(|v| v.driver_kind == kind).count();
        assert_eq!(count(DriverKind::Player), 1);
        assert!(snap.vehicles.iter().find(|v| v.is_player).is_some_and(|v| v.driver_kind == DriverKind::Player));
        assert!(count(DriverKind::Ai) >= 5);
        assert!(count(DriverKind::Human) >= 3);
        assert_eq!(count(DriverKind::Unknown), 1);
    }

    #[test]
    fn no_made_up_times_on_a_partial_first_lap() {
        // Opponents start partway round, so they have no sector times
        // until they have run a full lap from the line.
        let snap = DemoSim::new().step(DT);
        for v in snap.vehicles.iter().filter(|v| !v.is_player) {
            assert_eq!(v.current_sectors, [None, None, None], "{}", v.driver);
            assert_eq!(v.last_sectors, [None, None, None], "{}", v.driver);
        }
    }
}
