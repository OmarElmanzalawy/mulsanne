//! What the engineer page receives over its WebSocket: two kinds of JSON
//! messages, told apart by `type`.
//!
//! - `fast` ([`FAST_HZ`] a second): your car (`player`) and lap timing
//!   (`timing`), which change every frame.
//! - `slow` ([`SLOW_HZ`] a second): the session, the whole field
//!   (`vehicles`), strategy, and `sectors`: every car's best sectors
//!   (`cars`), each class's best (`classes`), and the completed laps this
//!   viewer hasn't had yet (`laps`).
//!
//! The fields keep the [`Snapshot`] shape (camelCase, as in `src/lib/types.ts`),
//! so the page can rebuild a `Snapshot` for the existing HUD widgets. Lists
//! of cars and laps are sent as a [`table`]: `{ fields, rows }`.

use serde::Serialize;
use serde_json::{json, Value};

use crate::model::Snapshot;
use crate::sectors::SectorTracker;

/// Messages per second for each kind. Set here only.
pub const FAST_HZ: u32 = 15;
pub const SLOW_HZ: u32 = 2;
/// Completed laps per slow message. A viewer who joins late catches up over a few messages.
pub const MAX_LAPS: usize = 200;
/// The game's raw cumulative sector times; `lastSectors`, `bestLapSectors`
/// and `currentSectors` replace them, and no widget reads them.
const DROPPED_VEHICLE_FIELDS: [&str; 6] = ["bestS1", "bestS2", "lastS1", "lastS2", "curS1", "curS2"];

/// Your car and lap timing.
pub fn fast(snap: &Snapshot) -> Value {
    let mut msg = json!({
        "type": "fast",
        "frame": snap.frame,
        "player": snap.player,
        "timing": snap.timing,
    });
    compact(&mut msg);
    msg
}

/// Which completed laps one viewer already has.
#[derive(Debug, Default)]
pub struct Cursor {
    session: Option<u64>,
    sent: usize,
}

/// The session, the field and the sector history. Moves `cursor` past the laps it includes.
pub fn slow(snap: &Snapshot, sectors: &SectorTracker, cursor: &mut Cursor) -> Value {
    slow_capped(snap, sectors, cursor, MAX_LAPS)
}

fn slow_capped(snap: &Snapshot, sectors: &SectorTracker, cursor: &mut Cursor, max_laps: usize) -> Value {
    let session = sectors.session();
    // A new viewer, or the history was cleared: start the laps over.
    let reset = cursor.session != Some(session);
    if reset {
        *cursor = Cursor { session: Some(session), sent: 0 };
    }
    let new = sectors.rows_since(cursor.sent);
    let laps = &new[..new.len().min(max_laps)];
    cursor.sent += laps.len();

    let mut vehicles = to_value(&snap.vehicles);
    if let Value::Array(list) = &mut vehicles {
        for car in list.iter_mut().filter_map(Value::as_object_mut) {
            for key in DROPPED_VEHICLE_FIELDS {
                car.remove(key);
            }
        }
    }
    let summary = sectors.summary();
    let mut msg = json!({
        "type": "slow",
        "frame": snap.frame,
        "source": snap.source,
        "connected": snap.connected,
        "inRealtime": snap.in_realtime,
        "gameVersion": snap.game_version,
        "session": snap.session,
        "vehicles": table(vehicles),
        "strategy": snap.strategy,
        "sectors": {
            "session": session,
            // The page drops the laps it has when this is true.
            "reset": reset,
            "laps": table(to_value(&laps)),
            // Laps still waiting for the next messages.
            "behind": new.len() - laps.len(),
            "cars": table(to_value(&summary.cars)),
            "classes": summary.classes,
        },
    });
    compact(&mut msg);
    msg
}

/// The whole sector history, in the same shape as a slow message's `sectors`.
pub fn history(sectors: &SectorTracker) -> Value {
    let summary = sectors.summary();
    let mut v = json!({
        "session": sectors.session(),
        "laps": table(to_value(&sectors.rows())),
        "cars": table(to_value(&summary.cars)),
        "classes": summary.classes,
    });
    compact(&mut v);
    v
}

fn to_value<T: Serialize>(x: &T) -> Value {
    serde_json::to_value(x).unwrap_or(Value::Null)
}

/// Turns a list of objects of one type into `{ "fields": [..], "rows": [[..], ..] }`,
/// so each field name is sent once rather than once per car. In a full grid
/// the names are most of the bytes. The page turns it back with
/// `rows.map(r => Object.fromEntries(fields.map((f, i) => [f, r[i]])))`.
fn table(list: Value) -> Value {
    let Value::Array(items) = list else { return list };
    let fields: Vec<String> =
        items.first().and_then(Value::as_object).map(|o| o.keys().cloned().collect()).unwrap_or_default();
    let rows: Vec<Value> = items
        .into_iter()
        .map(|item| match item {
            Value::Object(mut o) => Value::Array(fields.iter().map(|f| o.remove(f).unwrap_or(Value::Null)).collect()),
            other => other,
        })
        .collect();
    json!({ "fields": fields, "rows": rows })
}

/// Rounds every decimal number (4 places below 1, 3 above), which roughly
/// halves the message size; nothing on the page needs more.
fn compact(v: &mut Value) {
    match v {
        Value::Number(n) if n.is_f64() => {
            let x = n.as_f64().unwrap_or_default();
            let p = if x.abs() < 1.0 { 1e4 } else { 1e3 };
            *v = json!((x * p).round() / p);
        }
        Value::Array(items) => items.iter_mut().for_each(compact),
        Value::Object(fields) => fields.values_mut().for_each(compact),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demo::DemoSim;
    use crate::model::Vehicle;

    /// A demo session run for `seconds`, with the sector tracker fed every frame.
    fn run(seconds: f64) -> (Snapshot, SectorTracker) {
        let mut sim = DemoSim::new();
        let mut sectors = SectorTracker::default();
        let mut snap = sim.step(0.1);
        for _ in 0..(seconds * 10.0) as usize {
            snap = sim.step(0.1);
            sectors.update(&snap);
        }
        (snap, sectors)
    }

    /// What the page does with a table: back to a list of objects.
    fn objects(t: &Value) -> Vec<Value> {
        let fields = t["fields"].as_array().unwrap();
        t["rows"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| {
                let row = row.as_array().unwrap();
                assert_eq!(row.len(), fields.len());
                Value::Object(fields.iter().zip(row).map(|(f, v)| (f.as_str().unwrap().to_string(), v.clone())).collect())
            })
            .collect()
    }

    fn laps_in(msg: &Value) -> Vec<Value> {
        objects(&msg["sectors"]["laps"])
    }

    fn size(v: &Value) -> usize {
        v.to_string().len()
    }

    #[test]
    fn fast_messages_carry_your_car_and_stay_small() {
        let (snap, _) = run(30.0);
        let msg = fast(&snap);
        assert_eq!(msg["type"], "fast");
        assert!(msg["player"]["speed"].as_f64().unwrap() > 0.0);
        assert_eq!(msg["player"]["wheels"].as_array().unwrap().len(), 4);
        assert!(msg["timing"].get("deltaPb").is_some());
        assert!(msg.get("vehicles").is_none(), "the field goes in slow messages");
        let bytes = size(&msg);
        assert!(bytes < 4 * 1024, "fast message is {bytes} bytes");
    }

    #[test]
    fn slow_messages_fit_a_full_grid() {
        let (mut snap, sectors) = run(30.0);
        let template = snap.vehicles[0].clone();
        snap.vehicles = (0..70)
            .map(|i| Vehicle {
                id: i,
                driver: "Maximilian Alexander Featherstonehaugh-Wright".into(),
                team: "Very Long Endurance Racing Team Name Motorsport".into(),
                ..template.clone()
            })
            .collect();
        let msg = slow(&snap, &sectors, &mut Cursor::default());
        assert_eq!(objects(&msg["vehicles"]).len(), 70);
        let bytes = size(&msg);
        assert!(bytes < 48 * 1024, "slow message is {bytes} bytes");
    }

    #[test]
    fn tables_turn_back_into_the_same_objects() {
        let (snap, sectors) = run(10.0);
        let msg = slow(&snap, &sectors, &mut Cursor::default());
        let mut expected = to_value(&snap.vehicles);
        for car in expected.as_array_mut().unwrap() {
            for key in DROPPED_VEHICLE_FIELDS {
                car.as_object_mut().unwrap().remove(key);
            }
        }
        compact(&mut expected);
        assert_eq!(Value::Array(objects(&msg["vehicles"])), expected);
        assert_eq!(table(json!([])), json!({ "fields": [], "rows": [] }));
    }

    #[test]
    fn cars_carry_sectors_and_driver_kind_but_not_the_raw_splits() {
        let (snap, sectors) = run(10.0);
        let msg = slow(&snap, &sectors, &mut Cursor::default());
        let cars = objects(&msg["vehicles"]);
        let car = &cars[1];
        for key in ["driverKind", "lastSectors", "bestLapSectors", "currentSectors", "bestLap", "driver"] {
            assert!(car.get(key).is_some(), "missing {key}");
        }
        for key in DROPPED_VEHICLE_FIELDS {
            assert!(car.get(key).is_none(), "{key} should be dropped");
        }
        assert!(car.get("steamId").is_none());
        let kinds: Vec<&str> = cars.iter().filter_map(|v| v["driverKind"].as_str()).collect();
        assert!(kinds.contains(&"ai") && kinds.contains(&"human") && kinds.contains(&"player"), "{kinds:?}");
    }

    #[test]
    fn each_viewer_gets_every_lap_once() {
        // Long enough for every car to finish a lap or two.
        let (snap, sectors) = run(500.0);
        let total = sectors.rows().len();
        assert!(total > 20, "only {total} laps");

        let mut cursor = Cursor::default();
        let mut got = 0;
        let mut first = true;
        loop {
            let msg = slow(&snap, &sectors, &mut cursor);
            assert_eq!(msg["sectors"]["reset"], first, "only the first message resets");
            let laps = laps_in(&msg).len();
            assert!(laps <= MAX_LAPS);
            got += laps;
            first = false;
            if laps == 0 {
                break;
            }
        }
        assert_eq!(got, total, "every lap arrived exactly once");
        assert_eq!(slow(&snap, &sectors, &mut cursor)["sectors"]["behind"], 0);

        // A second viewer starts from the beginning on its own.
        let other = slow(&snap, &sectors, &mut Cursor::default());
        assert_eq!(laps_in(&other).len(), total.min(MAX_LAPS));
        assert!(!objects(&other["sectors"]["cars"]).is_empty());
        assert!(!other["sectors"]["classes"].as_array().unwrap().is_empty());
    }

    #[test]
    fn a_late_viewer_catches_up_a_few_laps_at_a_time() {
        let (snap, sectors) = run(500.0);
        let total = sectors.rows().len();
        let cap = 7;
        let mut cursor = Cursor::default();
        let mut got = Vec::new();
        loop {
            let msg = slow_capped(&snap, &sectors, &mut cursor, cap);
            let laps = laps_in(&msg);
            assert!(laps.len() <= cap);
            assert_eq!(msg["sectors"]["behind"], (total - got.len() - laps.len()) as u64);
            if laps.is_empty() {
                break;
            }
            got.extend(laps);
        }
        // All of them, oldest first, as the tracker recorded them.
        let mut expected = to_value(&sectors.rows());
        compact(&mut expected);
        assert_eq!(Value::Array(got), expected);
    }

    #[test]
    fn a_new_session_starts_the_laps_over() {
        let (snap, sectors) = run(300.0);
        let mut cursor = Cursor::default();
        while !laps_in(&slow(&snap, &sectors, &mut cursor)).is_empty() {}

        // Same tracker after a session change.
        let mut sectors = sectors;
        let mut other = snap.clone();
        other.session.track = "Another Track".into();
        sectors.update(&other);
        let msg = slow(&other, &sectors, &mut cursor);
        assert_eq!(msg["sectors"]["reset"], true);
        assert!(laps_in(&msg).is_empty());
    }

    #[test]
    fn rounding_keeps_numbers_short() {
        let mut v = json!({ "a": 1.234567, "b": [0.123456, 2], "c": { "d": -95.55555 }, "e": "x", "f": 7 });
        compact(&mut v);
        assert_eq!(v, json!({ "a": 1.235, "b": [0.1235, 2], "c": { "d": -95.556 }, "e": "x", "f": 7 }));
    }
}
