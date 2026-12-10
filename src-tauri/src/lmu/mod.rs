//! Native Le Mans Ultimate shared memory source.

pub mod layout;
pub mod penalties;
pub mod shm;

use std::collections::HashMap;

use layout::{cstr, read_at, ScoringInfo, TelemInfo, VehicleScoring};

use crate::model::{DriverKind, Player, Session, SessionKind, Snapshot, Source, Vehicle, Weather, Wheel};
use crate::sectors;

const KELVIN: f64 = 273.15;
const G: f64 = 9.80665;

fn mag(v: layout::Vec3) -> f64 {
    let (x, y, z) = (v.x, v.y, v.z);
    (x * x + y * y + z * z).sqrt()
}

/// Converts a copied `LMU_Data` block into a [`Snapshot`]. Timing and
/// strategy are filled in later by the recorder.
pub fn parse(buf: &[u8]) -> Snapshot {
    let game_version: i32 = read_at(buf, layout::OFF_GENERIC_GAME_VERSION);
    let info: ScoringInfo = read_at(buf, layout::OFF_SCORING_INFO);

    let num_vehicles = (info.num_vehicles.max(0) as usize).min(layout::MAX_VEHICLES);
    let mut vehicles: Vec<Vehicle> = (0..num_vehicles)
        .map(|i| {
            let v: VehicleScoring = read_at(
                buf,
                layout::OFF_SCORING_VEHICLES + i * std::mem::size_of::<VehicleScoring>(),
            );
            parse_vehicle(&v)
        })
        .collect();
    assign_class_places(&mut vehicles);

    let session = parse_session(&info);

    let active: u8 = read_at(buf, layout::OFF_TELEMETRY_ACTIVE_VEHICLES);
    // Telemetry is available for every car, not just the player: use it for tyre and energy info.
    let telemetry: HashMap<i32, TelemInfo> = (0..(active as usize).min(layout::MAX_VEHICLES))
        .map(|i| {
            let t: TelemInfo = read_at(buf, layout::OFF_TELEMETRY_INFO + i * std::mem::size_of::<TelemInfo>());
            (t.id, t)
        })
        .collect();
    for v in &mut vehicles {
        if let Some(t) = telemetry.get(&v.id) {
            v.model = cstr(&t.vehicle_model);
            v.tyre_compounds = telem_compounds(t);
            let wheels = t.wheels;
            let wear = wheels.iter().map(|w| { w.wear }).sum::<f64>() / 4.0;
            // Remote cars may report 0 when the server does not share wear.
            v.tyre_wear = (wear > 0.0 && wear <= 1.0).then_some(wear);
            // 0 for cars without virtual energy (or when not shared); the value may be 0..1 or 0..100.
            let ve = t.virtual_energy as f64;
            v.virtual_energy = (ve > 0.0).then(|| if ve > 1.0001 { ve / 100.0 } else { ve });
        }
    }
    let player_idx: u8 = read_at(buf, layout::OFF_TELEMETRY_PLAYER_IDX);
    let has_player: u8 = read_at(buf, layout::OFF_TELEMETRY_PLAYER_HAS_VEHICLE);

    let player = if has_player != 0 && (player_idx as usize) < (active as usize).min(layout::MAX_VEHICLES) {
        let t: TelemInfo = read_at(
            buf,
            layout::OFF_TELEMETRY_INFO + player_idx as usize * std::mem::size_of::<TelemInfo>(),
        );
        let scoring = vehicles.iter().find(|v| v.is_player).or_else(|| vehicles.iter().find(|v| v.id == t.id));
        let mut player = parse_player(&t, scoring, &info);
        player.ffb = read_at::<f32>(buf, layout::OFF_GENERIC_FFB_TORQUE) as f64;
        Some(player)
    } else {
        None
    };

    Snapshot {
        source: Source::Lmu,
        connected: true,
        in_realtime: info.in_realtime != 0,
        frame: 0,
        game_version,
        session,
        player,
        vehicles,
        timing: Default::default(),
        strategy: Default::default(),
    }
}

fn parse_session(info: &ScoringInfo) -> Session {
    let wind = info.wind;
    let (wx, wz) = (wind.x, wind.z);
    let remaining = if info.end_et > 0.0 { (info.end_et - info.current_et).max(0.0) } else { 0.0 };
    Session {
        track: cstr(&info.track_name),
        track_length: info.lap_dist,
        code: info.session,
        kind: SessionKind::from_code(info.session),
        phase: info.game_phase,
        current_et: info.current_et,
        end_et: info.end_et,
        time_remaining: if info.session_time_remaining > 0.0 { info.session_time_remaining as f64 } else { remaining },
        max_laps: info.max_laps,
        time_of_day: info.time_of_day as f64,
        yellow_flag_state: info.yellow_flag_state,
        sector_yellow: sector_yellow(info.sector_flag),
        sector_flags_raw: info.sector_flag,
        start_light: info.start_light,
        num_red_lights: info.num_red_lights,
        player_name: cstr(&info.player_name),
        weather: Weather {
            ambient_temp: info.ambient_temp,
            track_temp: info.track_temp,
            raining: info.raining,
            dark_cloud: info.dark_cloud,
            cloud_coverage: info.cloud_coverage,
            wind_speed: (wx * wx + wz * wz).sqrt(),
            wind_direction: wx.atan2(wz),
            min_wetness: info.min_path_wetness,
            max_wetness: info.max_path_wetness,
            avg_wetness: info.avg_path_wetness,
            grip_level: info.track_grip_level,
        },
    }
}

/// The scoring array is indexed like `mSector` (0 = S3, 1 = S1, 2 = S2).
/// LMU reports 11 for a green sector and 1 (rF2 convention) for a local yellow.
fn sector_yellow(raw: [i8; 3]) -> [bool; 3] {
    let yellow = |v: i8| v == 1;
    [yellow(raw[1]), yellow(raw[2]), yellow(raw[0])]
}

/// The game numbers sectors 1, 2, 0 (0 = the last one); we use 1, 2, 3.
fn sector_number(raw: i8) -> u8 {
    match raw {
        1 => 1,
        2 => 2,
        _ => 3,
    }
}

fn parse_vehicle(v: &VehicleScoring) -> Vehicle {
    let pos = v.pos;
    Vehicle {
        id: v.id,
        place: v.place,
        class_place: 0,
        driver: cstr(&v.driver_name),
        vehicle: cstr(&v.vehicle_name),
        veh_file: veh_stem(&cstr(&v.veh_filename)),
        team: cstr(&v.pit_group),
        class: cstr(&v.vehicle_class),
        is_player: v.is_player != 0,
        total_laps: v.total_laps,
        lap_dist: v.lap_dist,
        sector: sector_number(v.sector),
        best_lap: v.best_lap_time,
        last_lap: v.last_lap_time,
        best_s1: v.best_sector1,
        best_s2: v.best_sector2,
        last_s1: v.last_sector1,
        last_s2: v.last_sector2,
        cur_s1: v.cur_sector1,
        cur_s2: v.cur_sector2,
        time_behind_next: v.time_behind_next,
        laps_behind_next: v.laps_behind_next,
        time_behind_leader: v.time_behind_leader,
        laps_behind_leader: v.laps_behind_leader,
        time_into_lap: v.time_into_lap,
        estimated_lap_time: v.estimated_lap_time,
        in_pits: v.in_pits != 0,
        pit_state: v.pit_state,
        in_garage: v.in_garage_stall != 0,
        num_pitstops: v.num_pitstops,
        num_penalties: v.num_penalties,
        finish_status: v.finish_status,
        flag: v.flag,
        fuel_fraction: v.fuel_fraction as f64 / 255.0,
        control: v.control,
        speed: mag(v.local_vel),
        pos: [pos.x, pos.y, pos.z],
        number: car_number(&cstr(&v.vehicle_name)),
        driver_kind: DriverKind::from_scoring(v.is_player != 0, v.control, v.steam_id),
        last_sectors: sectors::split(v.last_sector1, v.last_sector2, v.last_lap_time),
        best_lap_sectors: sectors::split(
            v.best_lap_sector1 as f64,
            v.best_lap_sector2 as f64,
            v.best_lap_time,
        ),
        current_sectors: sectors::current(v.cur_sector1, v.cur_sector2, sector_number(v.sector)),
        steam_id: v.steam_id,
        ..Default::default()
    }
}

/// "Toyota Racing 2026 #7:WEC" -> "7".
/// Strips any folder and the extension from a `.VEH` file name.
fn veh_stem(name: &str) -> String {
    let file = name.rsplit(['\\', '/']).next().unwrap_or(name);
    file.split('.').next().unwrap_or(file).to_string()
}

pub fn car_number(name: &str) -> String {
    name.split_once('#')
        .map(|(_, rest)| rest.chars().take_while(|c| c.is_ascii_alphanumeric()).collect())
        .unwrap_or_default()
}

/// Fills `class_place` (1-based position within the vehicle's class).
pub fn assign_class_places(vehicles: &mut [Vehicle]) {
    let mut order: Vec<usize> = (0..vehicles.len()).collect();
    order.sort_by_key(|&i| vehicles[i].place);
    let mut counters: HashMap<String, u16> = HashMap::new();
    for i in order {
        let c = counters.entry(vehicles[i].class.clone()).or_insert(0);
        *c += 1;
        vehicles[i].class_place = *c;
    }
}

fn telem_compounds(t: &TelemInfo) -> [String; 4] {
    let wheels = t.wheels;
    corner_compounds(
        [cstr(&t.front_tire_compound_name), cstr(&t.rear_tire_compound_name)],
        wheels.map(|w| w.compound_type),
    )
}

/// `mCompoundType` values, indexed by the value.
const COMPOUND_TYPES: [&str; 4] = ["Soft", "Medium", "Hard", "Wet"];

/// The game names one compound per axle, which cannot describe a set that differs across an axle,
/// so each corner uses its own type. All zeros means either four softs or no per-wheel data;
/// the axle names are right in both cases.
fn corner_compounds(axle_names: [String; 2], wheel_types: [u8; 4]) -> [String; 4] {
    let reported = wheel_types.iter().any(|&t| t != 0);
    std::array::from_fn(|i| match COMPOUND_TYPES.get(usize::from(wheel_types[i])) {
        Some(name) if reported => (*name).to_string(),
        _ => axle_names[usize::from(i >= 2)].clone(),
    })
}

fn parse_wheel(w: &layout::TelemWheel, compound: String) -> Wheel {
    let t = w.temperature;
    let inner = w.tire_inner_layer_temperature;
    Wheel {
        surface_temp: [t[0] - KELVIN, t[1] - KELVIN, t[2] - KELVIN],
        inner_temp: [inner[0] - KELVIN, inner[1] - KELVIN, inner[2] - KELVIN],
        carcass_temp: w.tire_carcass_temperature - KELVIN,
        optimal_temp: {
            let o = w.optimal_temp as f64;
            // Reported in Kelvin by current builds; tolerate Celsius as well.
            if o > 200.0 { o - KELVIN } else { o }
        },
        pressure: w.pressure,
        wear: w.wear,
        compound,
        brake_temp: w.brake_temp,
        ride_height: w.ride_height,
        flat: w.flat != 0,
        detached: w.detached != 0,
        surface_type: w.surface_type,
    }
}

fn parse_player(t: &TelemInfo, scoring: Option<&Vehicle>, info: &ScoringInfo) -> Player {
    let vel = t.local_vel;
    let acc = t.local_accel;
    let pos = t.pos;
    let ori_z = t.ori[2];
    let (oz_x, oz_z) = (ori_z.x, ori_z.z);
    let wheels = t.wheels;
    let compounds = telem_compounds(t);

    Player {
        id: t.id,
        vehicle_name: cstr(&t.vehicle_name),
        vehicle_model: cstr(&t.vehicle_model),
        veh_file: scoring.map(|s| s.veh_file.clone()).unwrap_or_default(),
        vehicle_class: scoring.map(|s| s.class.clone()).unwrap_or_default(),
        elapsed_time: t.elapsed_time,
        lap_number: t.lap_number,
        lap_start_et: t.lap_start_et,
        lap_dist: scoring.map(|s| s.lap_dist).unwrap_or(0.0),
        sector: scoring.map(|s| s.sector as i8).unwrap_or(0),
        in_pits: scoring.map(|s| s.in_pits).unwrap_or(false) || t.current_sector < 0,

        speed: mag(vel),
        gear: t.gear,
        max_gears: t.max_gears,
        rpm: t.engine_rpm,
        max_rpm: t.engine_max_rpm,
        throttle: t.filtered_throttle,
        brake: t.filtered_brake,
        clutch: t.filtered_clutch,
        steering: t.filtered_steering,
        raw_throttle: t.unfiltered_throttle,
        raw_brake: t.unfiltered_brake,
        raw_steering: t.unfiltered_steering,
        steering_range_deg: t.physical_steering_wheel_range as f64,
        g_lat: acc.x / G,
        g_long: -acc.z / G,
        pos: [pos.x, pos.y, pos.z],
        yaw: oz_x.atan2(oz_z),

        fuel: t.fuel,
        fuel_capacity: t.fuel_capacity,
        virtual_energy: t.virtual_energy as f64,
        battery: t.battery_charge_fraction,
        regen_kw: t.regen as f64,
        electric_motor_state: t.electric_boost_motor_state,
        water_temp: t.engine_water_temp,
        oil_temp: t.engine_oil_temp,
        turbo_boost: t.turbo_boost_pressure,

        delta_best: t.delta_best,
        lap_invalidated: t.lap_invalidated != 0,
        track_limits_steps: t.track_limits_steps,
        track_limits_steps_per_penalty: info.track_limits_steps_per_penalty,
        track_limits_steps_per_point: info.track_limits_steps_per_point,
        lift_and_coast: t.lift_and_coast_progress as f64 / 255.0,

        tc: t.tc,
        tc_max: t.tc_max,
        tc_slip: t.tc_slip,
        tc_cut: t.tc_cut,
        abs: t.abs,
        abs_max: t.abs_max,
        tc_active: t.tc_active != 0,
        abs_active: t.abs_active != 0,
        motor_map: t.motor_map,
        motor_map_max: t.motor_map_max,
        migration: t.migration,
        front_arb: t.front_anti_sway,
        rear_arb: t.rear_anti_sway,
        brake_bias_front: 1.0 - t.rear_brake_bias,
        speed_limiter: t.speed_limiter_active != 0 || t.speed_limiter != 0,
        headlights: t.headlights != 0,
        wipers: t.wiper_state,
        ignition: t.ignition_starter,
        anti_stall: t.anti_stall_activated != 0,
        ffb: 0.0,

        overheating: t.overheating != 0,
        detached: t.detached != 0,
        dents: t.dent_severity,
        damage: None,
        last_impact_magnitude: t.last_impact_magnitude,
        last_impact_et: t.last_impact_et,

        gap_ahead: t.time_gap_car_ahead as f64,
        gap_behind: t.time_gap_car_behind as f64,

        front_compound: cstr(&t.front_tire_compound_name),
        rear_compound: cstr(&t.rear_tire_compound_name),
        wheels: std::array::from_fn(|i| parse_wheel(&wheels[i], compounds[i].clone())),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn parses_car_numbers() {
        assert_eq!(super::car_number("Toyota Racing 2026 #7:WEC"), "7");
        assert_eq!(super::car_number("Aston Martin THOR Team 2026 #007:WEC"), "007");
        assert_eq!(super::car_number("No number"), "");
    }

    fn compounds(wheel_types: [u8; 4]) -> [String; 4] {
        super::corner_compounds(["Hard".into(), "Medium".into()], wheel_types)
    }

    #[test]
    fn names_each_corner_from_its_own_type() {
        // A diagonal split, as the game reports it while naming both axles "Medium".
        assert_eq!(compounds([1, 3, 3, 1]), ["Medium", "Wet", "Wet", "Medium"]);
        assert_eq!(compounds([2, 2, 0, 1]), ["Hard", "Hard", "Soft", "Medium"]);
    }

    #[test]
    fn falls_back_to_axle_names_without_wheel_data() {
        assert_eq!(compounds([0, 0, 0, 0]), ["Hard", "Hard", "Medium", "Medium"]);
    }

    #[test]
    fn falls_back_to_the_axle_name_for_an_unknown_type() {
        assert_eq!(compounds([9, 1, 1, 1]), ["Hard", "Medium", "Medium", "Medium"]);
    }

    use super::layout::{read_at, VehicleScoring};
    use crate::model::DriverKind;

    /// A scoring entry with every field zero, as the game sends for an empty slot.
    fn blank() -> VehicleScoring {
        read_at(&vec![0u8; std::mem::size_of::<VehicleScoring>()], 0)
    }

    fn near(a: Option<f64>, b: f64) -> bool {
        a.is_some_and(|a| (a - b).abs() < 1e-3)
    }

    #[test]
    fn reads_every_cars_sectors_from_the_game() {
        let mut v = blank();
        // Last lap: S1 30.0, S2 40.0, S3 30.0 (the game sends S1+S2 as "sector 2").
        v.last_sector1 = 30.0;
        v.last_sector2 = 70.0;
        v.last_lap_time = 100.0;
        // Best lap: S1 29.5, S2 39.5, S3 29.5.
        v.best_lap_sector1 = 29.5;
        v.best_lap_sector2 = 69.0;
        v.best_lap_time = 98.5;
        // On a new lap, in sector 3 (the game calls it 0), with S1 and S2 done.
        v.sector = 0;
        v.cur_sector1 = 31.0;
        v.cur_sector2 = 72.0;

        let car = super::parse_vehicle(&v);
        let [s1, s2, s3] = car.last_sectors;
        assert!(near(s1, 30.0) && near(s2, 40.0) && near(s3, 30.0), "last: {:?}", car.last_sectors);
        let [s1, s2, s3] = car.best_lap_sectors;
        assert!(near(s1, 29.5) && near(s2, 39.5) && near(s3, 29.5), "best: {:?}", car.best_lap_sectors);
        let [s1, s2, s3] = car.current_sectors;
        assert!(near(s1, 31.0) && near(s2, 41.0) && s3.is_none(), "current: {:?}", car.current_sectors);
        assert_eq!(car.sector, 3);
    }

    #[test]
    fn a_car_without_laps_has_no_sector_times() {
        let mut v = blank();
        // The game sends -1 for times that don't exist yet. (The struct is
        // packed like the game's memory, so each field is set directly.)
        v.last_sector1 = -1.0;
        v.last_sector2 = -1.0;
        v.last_lap_time = -1.0;
        v.best_lap_time = -1.0;
        let car = super::parse_vehicle(&v);
        assert_eq!(car.last_sectors, [None, None, None]);
        assert_eq!(car.best_lap_sectors, [None, None, None]);
        assert_eq!(car.current_sectors, [None, None, None]);
    }

    #[test]
    fn tells_you_ai_and_other_players_apart() {
        let kind = |is_player: bool, control: i8, steam_id: u64| {
            let mut v = blank();
            v.is_player = is_player as u8;
            v.control = control;
            v.steam_id = steam_id;
            super::parse_vehicle(&v).driver_kind
        };
        assert_eq!(kind(true, 0, 765), DriverKind::Player);
        // Your car stays yours while the AI drives it (e.g. into the pits).
        assert_eq!(kind(true, 1, 765), DriverKind::Player);
        assert_eq!(kind(false, 1, 0), DriverKind::Ai);
        assert_eq!(kind(false, 2, 76561198000000000), DriverKind::Human);
        // Online car without a Steam account: could be server AI, so no guess.
        assert_eq!(kind(false, 2, 0), DriverKind::Unknown);
        // Replays and empty slots.
        assert_eq!(kind(false, 3, 0), DriverKind::Unknown);
        assert_eq!(kind(false, -1, 0), DriverKind::Unknown);
    }

    #[test]
    fn steam_ids_stay_inside_the_app() {
        let mut v = blank();
        v.control = 2;
        v.steam_id = 76561198000000000;
        let json = serde_json::to_value(super::parse_vehicle(&v)).unwrap();
        assert!(json.get("steamId").is_none());
        assert_eq!(json["driverKind"], "human");
        assert_eq!(json["lastSectors"], serde_json::json!([null, null, null]));
    }
}
