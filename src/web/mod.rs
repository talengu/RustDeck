use std::sync::Arc;

use axum::{
    Json, Router,
    extract::{Request, State},
    http::{StatusCode, header::AUTHORIZATION},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
};

use crate::state::AppState;

pub mod api;
pub mod assets;
pub mod ws;

pub fn router(state: Arc<AppState>) -> Router {
    let protected = Router::new()
        .route("/api/volume/master", post(api::volume_master))
        .route("/api/volume/mute", post(api::volume_mute))
        .route("/api/volume/apps", get(api::volume_apps))
        .route("/api/volume/app/{id}", post(api::volume_app))
        .route("/api/media/{action}", post(api::media))
        .route("/api/config", get(api::get_config).post(api::save_config))
        .route("/api/plugins", get(api::list_plugins))
        .route("/api/plugins/{id}/run", post(api::run_plugin))
        .route(
            "/api/obs/qr",
            post(api::obs_qr).layer(axum::extract::DefaultBodyLimit::max(10 * 1024 * 1024)),
        )
        .route("/api/obs/state", get(api::obs_state))
        .route("/api/pointer/move", post(api::pointer_move))
        .route("/api/pointer/click", post(api::pointer_click))
        .route("/api/pointer/scroll", post(api::pointer_scroll))
        .route("/api/keyboard/key", post(api::keyboard_key))
        .route("/api/keyboard/text", post(api::keyboard_text))
        .route("/api/apps", get(api::list_apps))
        .route("/api/apps/launch", post(api::launch_app))
        .route_layer(middleware::from_fn_with_state(state.clone(), require_auth));

    Router::new()
        .route("/", get(assets::panel))
        .route("/settings", get(assets::settings))
        .route("/wiki", get(assets::wiki))
        .route("/assets/{*path}", get(assets::asset))
        .route("/api/status", get(api::status))
        .route("/api/capabilities", get(api::capabilities))
        .route("/api/network", get(api::network))
        .route("/api/network/qr", get(api::network_qr))
        .route("/ws", get(ws::handler))
        .merge(protected)
        .with_state(state)
}

async fn require_auth(
    State(state): State<Arc<AppState>>,
    request: Request,
    next: Next,
) -> Response {
    let expected = state.config.read().await.server.auth_token.clone();
    if expected.is_empty() {
        return next.run(request).await;
    }

    let provided = request
        .headers()
        .get(AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "));

    if provided == Some(expected.as_str()) {
        next.run(request).await
    } else {
        unauthorized()
    }
}

pub(crate) async fn token_matches(state: &AppState, token: Option<&str>) -> bool {
    let expected = state.config.read().await.server.auth_token.clone();
    if expected.is_empty() {
        return true;
    }
    token == Some(expected.as_str())
}

fn unauthorized() -> Response {
    (
        StatusCode::UNAUTHORIZED,
        Json(serde_json::json!({ "error": "unauthorized" })),
    )
        .into_response()
}
