//! History for the engineer page, as JSON over plain HTTP (the token check
//! applies here too):
//!
//! - `GET /api/sectors`: every car's completed laps this session, in the
//!   same shape as a slow message's `sectors`.
//! - `GET /api/track-map`: the current track's outline, or `null` before
//!   one has been recorded.
//! - `GET /api/laps`: your recorded laps at the current track in the
//!   current car, from every session, fastest first.
//! - `GET /api/laps/{id}/trace`: one recorded lap's telemetry (30 samples a second).

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use serde::Serialize;
use serde_json::json;

use super::server::Ctx;
use super::stream;
use crate::db::DbResult;
use crate::recorder::car_key;

/// Most laps `/api/laps` returns.
const MAX_LAPS: i64 = 200;

pub(super) fn routes() -> Router<Ctx> {
    Router::new()
        .route("/api/sectors", get(sectors))
        .route("/api/track-map", get(track_map))
        .route("/api/laps", get(laps))
        .route("/api/laps/{id}/trace", get(trace))
}

async fn sectors(State(ctx): State<Ctx>) -> Response {
    let sectors = ctx.shared.sectors.read().unwrap_or_else(|e| e.into_inner());
    Json(stream::history(&sectors)).into_response()
}

/// The current track, and your car's database name (`None` while not driving).
fn current(ctx: &Ctx) -> (String, Option<String>) {
    let snap = ctx.shared.latest.read().unwrap_or_else(|e| e.into_inner());
    (snap.session.track.clone(), snap.player.as_ref().map(car_key))
}

async fn track_map(State(ctx): State<Ctx>) -> Response {
    let (track, _) = current(&ctx);
    if track.is_empty() {
        return Json(json!(null)).into_response();
    }
    blocking(move || ctx.db.track_map(&track)).await
}

#[derive(Serialize)]
struct Laps {
    track: String,
    car: Option<String>,
    laps: Vec<crate::db::LapRecord>,
}

async fn laps(State(ctx): State<Ctx>) -> Response {
    let (track, car) = current(&ctx);
    let Some(car_name) = car.clone().filter(|_| !track.is_empty()) else {
        return Json(Laps { track, car, laps: Vec::new() }).into_response();
    };
    blocking(move || {
        let laps = ctx.db.list_track_laps(&track, Some(&car_name), false, MAX_LAPS)?;
        Ok(Laps { track, car, laps })
    })
    .await
}

async fn trace(State(ctx): State<Ctx>, Path(id): Path<i64>) -> Response {
    match tokio::task::spawn_blocking(move || ctx.db.find_lap_trace(id)).await {
        Ok(Ok(Some(trace))) => Json(trace).into_response(),
        Ok(Ok(None)) => (StatusCode::NOT_FOUND, "No such lap.").into_response(),
        Ok(Err(e)) => (StatusCode::INTERNAL_SERVER_ERROR, e).into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()).into_response(),
    }
}

/// Runs a database read on a thread meant for blocking work, so it can't
/// hold up the live streams, and answers with its result as JSON.
async fn blocking<T, F>(read: F) -> Response
where
    T: Serialize + Send + 'static,
    F: FnOnce() -> DbResult<T> + Send + 'static,
{
    match tokio::task::spawn_blocking(read).await {
        Ok(Ok(value)) => Json(value).into_response(),
        Ok(Err(e)) => (StatusCode::INTERNAL_SERVER_ERROR, e).into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()).into_response(),
    }
}
