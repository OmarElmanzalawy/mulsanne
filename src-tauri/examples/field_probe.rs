//! Dumps per-car telemetry (tyres, track limits) for every active vehicle,
//! then every car's driver type and sector times as the engineer page sees them.
//! `cargo run --example field_probe`

use lm_overlay_lib::lmu::layout::{self, cstr, read_at, ScoringInfo, TelemInfo, VehicleScoring};
use lm_overlay_lib::lmu::shm::LmuSharedMemory;

fn main() {
    let mem = LmuSharedMemory::open().expect("LMU not running");
    let mut buf = vec![0u8; layout::TOTAL_SIZE];
    mem.wait_for_frame(500);
    mem.copy_into(&mut buf);
    let info: ScoringInfo = read_at(&buf, layout::OFF_SCORING_INFO);
    let (tl_pen, tl_pt) = (info.track_limits_steps_per_penalty, info.track_limits_steps_per_point);
    println!("track={} session={} steps/penalty={} steps/point={}", cstr(&info.track_name), info.session, tl_pen, tl_pt);
    let parsed = lm_overlay_lib::lmu::parse(&buf);
    if let Some(p) = &parsed.player {
        println!("parsed player compounds={:?}", p.wheels.each_ref().map(|w| w.compound.as_str()));
    }
    let active: u8 = read_at(&buf, layout::OFF_TELEMETRY_ACTIVE_VEHICLES);
    let player: u8 = read_at(&buf, layout::OFF_TELEMETRY_PLAYER_IDX);
    println!("active telemetry vehicles={active} playerIdx={player} scoring vehicles={}", info.num_vehicles);
    for i in 0..(active as usize).min(layout::MAX_VEHICLES) {
        let t: TelemInfo = read_at(&buf, layout::OFF_TELEMETRY_INFO + i * std::mem::size_of::<TelemInfo>());
        let w = t.wheels;
        let wear: Vec<String> = w.iter().map(|x| format!("{:.3}", { x.wear })).collect();
        let comp: Vec<String> = w.iter().map(|x| format!("{}/{}", x.compound_index, x.compound_type)).collect();
        let id = t.id;
        println!(
            "#{i:02} id={id} {:?} model={:?} class={} champ={} F={:?} R={:?} idx={}/{} wear={:?} comp={:?} tlSteps={} lapInv={}",
            cstr(&t.vehicle_name), cstr(&t.vehicle_model), t.vehicle_class, t.vehicle_championship,
            cstr(&t.front_tire_compound_name), cstr(&t.rear_tire_compound_name),
            t.front_tire_compound_index, t.rear_tire_compound_index, wear, comp, t.track_limits_steps, t.lap_invalidated
        );
    }
    for i in 0..(info.num_vehicles.max(0) as usize).min(5) {
        let v: VehicleScoring = read_at(&buf, layout::OFF_SCORING_VEHICLES + i * std::mem::size_of::<VehicleScoring>());
        println!("scoring id={} {:?} veh={:?} file={:?} pits={} penalties={}", { v.id }, cstr(&v.driver_name), cstr(&v.vehicle_name), cstr(&v.veh_filename), { v.num_pitstops }, { v.num_penalties });
    }
    drivers_and_sectors(&buf, &info, &parsed);
}

/// Every car's raw driver fields (`control`: -1 nobody, 0 you, 1 AI, 2 remote
/// player, 3 replay) next to the kind the app makes of them, and its sector
/// times: raw from the game (S2 cumulative) and split as the engineer page shows them.
fn drivers_and_sectors(buf: &[u8], info: &ScoringInfo, parsed: &lm_overlay_lib::model::Snapshot) {
    let t = |x: f64| if x > 0.0 { format!("{x:.3}") } else { "-".into() };
    let split = |s: &[Option<f64>; 3]| s.map(|x| x.map_or("-".into(), |x| format!("{x:.3}"))).join(" / ");
    println!();
    println!("drivers and sectors ({} cars, game time {:.1} s):", { info.num_vehicles }, { info.current_et });
    let mut cars: Vec<VehicleScoring> = (0..(info.num_vehicles.max(0) as usize).min(layout::MAX_VEHICLES))
        .map(|i| read_at(buf, layout::OFF_SCORING_VEHICLES + i * std::mem::size_of::<VehicleScoring>()))
        .collect();
    cars.sort_by_key(|v| v.place);
    for v in &cars {
        let id = { v.id };
        let seen = parsed.vehicles.iter().find(|p| p.id == id);
        println!(
            "P{:>2} id={id:<3} {:<10} {:<24} player={} control={:>2} steamId={:<17} kind={:<8} server={}",
            { v.place },
            cstr(&v.vehicle_class),
            format!("{:?}", cstr(&v.driver_name)),
            { v.is_player },
            { v.control },
            { v.steam_id },
            seen.map_or("?".into(), |p| format!("{:?}", p.driver_kind)),
            { v.server_scored },
        );
        println!(
            "      raw  last S1={} S1+S2={} lap={} | best S1={} S1+S2={} lap={} | bestLap S1={} S1+S2={} | now S1={} S1+S2={} laps={} sector={}",
            t(v.last_sector1),
            t(v.last_sector2),
            t(v.last_lap_time),
            t(v.best_sector1),
            t(v.best_sector2),
            t(v.best_lap_time),
            t(v.best_lap_sector1 as f64),
            t(v.best_lap_sector2 as f64),
            t(v.cur_sector1),
            t(v.cur_sector2),
            { v.total_laps },
            { v.sector },
        );
        if let Some(p) = seen {
            println!(
                "      page last {} | bestLap {} | now {}",
                split(&p.last_sectors),
                split(&p.best_lap_sectors),
                split(&p.current_sectors)
            );
        }
    }
}
