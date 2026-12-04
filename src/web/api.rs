use std::collections::HashSet;
use std::sync::Arc;

use axum::{
    Json,
    body::Bytes,
    extract::{Path, State},
    http::{HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
};
use serde::{Deserialize, Serialize};

use crate::config::{Button, Config, InputConfig, ObsConfig, ServerConfig, UiConfig};
use crate::events::{ServerEvent, StatusSnapshot};
use crate::obs::{ObsClient, ObsQrInfo};
use crate::platform::{AppSession, Capabilities, InstalledApp, PlatformError};
use crate::plugin::{PluginContext, PluginInfo};
use crate::state::AppState;

#[derive(Serialize)]
pub struct ConfigView {
    pub server: ServerView,
    pub ui: UiConfig,
    pub obs: ObsView,
    pub input: InputConfig,
    pub buttons: Vec<Button>,
}

#[derive(Serialize)]
pub struct ServerView {
    pub bind: String,
    pub port: u16,
    pub auth_token_set: bool,
}

#[derive(Serialize)]
pub struct InstalledAppsResponse {
    pub apps: Vec<InstalledApp>,
}

#[derive(Serialize)]
pub struct ObsView {
    pub enabled: bool,
    pub host: String,
    pub port: u16,
    pub password_set: bool,
    pub mic_input: String,
    pub webcam_scene: String,
    pub webcam_source: String,
}

#[derive(Deserialize)]
pub struct ConfigUpdate {
    pub server: ServerUpdate,
    pub ui: UiConfig,
    pub obs: ObsUpdate,
    #[serde(default)]
    pub input: InputConfig,
    pub buttons: Vec<Button>,
}

#[derive(Deserialize)]
pub struct ServerUpdate {
    pub bind: String,
    pub port: u16,
    #[serde(default)]
    pub auth_token: Option<String>,
}

#[derive(Deserialize)]
pub struct ObsUpdate {
    pub enabled: bool,
    pub host: String,
    pub port: u16,
    #[serde(default)]
    pub password: Option<String>,
    #[serde(default)]
    pub mic_input: Option<String>,
    #[serde(default)]
    pub webcam_scene: Option<String>,
    #[serde(default)]
    pub webcam_source: Option<String>,
}

#[derive(Deserialize)]
pub struct VolumeRequest {
    pub level: Option<u8>,
    pub delta: Option<i32>,
}

pub struct ApiError {
    status: StatusCode,
    message: String,
}

impl ApiError {
    pub fn bad_request(message: impl Into<String>) -> Self {
        Self {
            status: StatusCode::BAD_REQUEST,
            message: message.into(),
        }
    }

    pub fn internal(message: impl Into<String>) -> Self {
        Self {
            status: StatusCode::INTERNAL_SERVER_ERROR,
            message: message.into(),
        }
    }
}

impl From<PlatformError> for ApiError {
    fn from(err: PlatformError) -> Self {
        let status = match &err {
            PlatformError::Unsupported(_) => StatusCode::NOT_IMPLEMENTED,
            PlatformError::PermissionDenied(_) => StatusCode::FORBIDDEN,
            PlatformError::DeviceUnavailable(_) | PlatformError::Backend(_) => {
                StatusCode::INTERNAL_SERVER_ERROR
            }
        };
        Self {
            status,
            message: err.to_string(),
        }
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (
            self.status,
            Json(serde_json::json!({ "error": self.message })),
        )
            .into_response()
    }
}

#[derive(Serialize)]
pub struct CapabilitiesView {
    #[serde(flatten)]
    pub platform: Capabilities,
    pub auth_required: bool,
    pub obs: bool,
}

pub async fn status(State(state): State<Arc<AppState>>) -> Json<StatusSnapshot> {
    Json(state.snapshot().await)
}

pub async fn capabilities(State(state): State<Arc<AppState>>) -> Json<CapabilitiesView> {
    let config = state.config.read().await;
    let auth_required = !config.server.auth_token.is_empty();
    let obs = config.obs.enabled;
    drop(config);
    Json(CapabilitiesView {
        platform: state.capabilities.clone(),
        auth_required,
        obs,
    })
}

#[derive(Serialize)]
pub struct NetworkView {
    pub lan_ip: String,
    pub port: u16,
    pub url: String,
}

pub async fn network(State(state): State<Arc<AppState>>) -> Json<NetworkView> {
    let port = state.config.read().await.server.port;
    let lan_ip = crate::net::lan_ip().unwrap_or_else(|| "127.0.0.1".to_string());
    Json(NetworkView {
        url: format!("http://{lan_ip}:{port}/"),
        lan_ip,
        port,
    })
}

pub async fn network_qr(State(state): State<Arc<AppState>>) -> Result<Response, ApiError> {
    let port = state.config.read().await.server.port;
    let lan_ip = crate::net::lan_ip().unwrap_or_else(|| "127.0.0.1".to_string());
    let url = format!("http://{lan_ip}:{port}/");
    let png = render_qr_png(&url)
        .map_err(|err| ApiError::internal(format!("生成二维码失败：{err}")))?;

    let mut response = (StatusCode::OK, png).into_response();
    response
        .headers_mut()
        .insert(header::CONTENT_TYPE, HeaderValue::from_static("image/png"));
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    Ok(response)
}

fn render_qr_png(data: &str) -> anyhow::Result<Vec<u8>> {
    let code = qrcode::QrCode::new(data.as_bytes())
        .map_err(|err| anyhow::anyhow!("QR encode failed: {err}"))?;
    let width = code.width();
    let scale = 8u32;
    let border = 4u32;
    let size = (width as u32 + border * 2) * scale;

    let mut canvas = image::GrayImage::new(size, size);
    for pixel in canvas.pixels_mut() {
        *pixel = image::Luma([255u8]);
    }
    let colors = code.to_colors();
    for y in 0..width {
        for x in 0..width {
            if colors[y * width + x] == qrcode::Color::Dark {
                let px = (x as u32 + border) * scale;
                let py = (y as u32 + border) * scale;
                for dy in 0..scale {
                    for dx in 0..scale {
                        canvas.put_pixel(px + dx, py + dy, image::Luma([0u8]));
                    }
                }
            }
        }
    }

    let mut buffer = Vec::new();
    let mut cursor = std::io::Cursor::new(&mut buffer);
    use image::ImageEncoder;
    image::codecs::png::PngEncoder::new(&mut cursor).write_image(
        canvas.as_raw(),
        size,
        size,
        image::ExtendedColorType::L8,
    )?;
    Ok(buffer)
}

pub async fn volume_master(
    State(state): State<Arc<AppState>>,
    Json(request): Json<VolumeRequest>,
) -> Result<Json<StatusSnapshot>, ApiError> {
    match (request.level, request.delta) {
        (Some(_), Some(_)) => Err(ApiError::bad_request(
            "provide either level or delta, not both",
        )),
        (None, None) => Err(ApiError::bad_request("provide level or delta")),
        (Some(level), None) => {
            state.audio.set_master_volume(level.min(100))?;
            Ok(Json(publish_status(&state).await))
        }
        (None, Some(delta)) => {
            state.audio.change_master_volume(delta)?;
            Ok(Json(publish_status(&state).await))
        }
    }
}

pub async fn volume_mute(
    State(state): State<Arc<AppState>>,
) -> Result<Json<StatusSnapshot>, ApiError> {
    state.audio.toggle_mute()?;
    Ok(Json(publish_status(&state).await))
}

pub async fn volume_apps(
    State(state): State<Arc<AppState>>,
) -> Result<Json<Vec<AppSession>>, ApiError> {
    Ok(Json(state.audio.list_app_sessions()?))
}

pub async fn volume_app(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    Json(request): Json<VolumeLevel>,
) -> Result<StatusCode, ApiError> {
    state.audio.set_app_volume(&id, request.level.min(100))?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
pub struct VolumeLevel {
    pub level: u8,
}

pub async fn media(
    State(state): State<Arc<AppState>>,
    Path(action): Path<String>,
) -> Result<StatusCode, ApiError> {
    match action.as_str() {
        "play_pause" => state.media.play_pause()?,
        "next" => state.media.next()?,
        "prev" => state.media.prev()?,
        "stop" => state.media.stop()?,
        other => {
            return Err(ApiError::bad_request(format!(
                "unknown media action: {other}"
            )));
        }
    }
    publish_status(&state).await;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn get_config(State(state): State<Arc<AppState>>) -> Json<ConfigView> {
    let config = state.config.read().await;
    Json(ConfigView {
        server: ServerView {
            bind: config.server.bind.clone(),
            port: config.server.port,
            auth_token_set: !config.server.auth_token.is_empty(),
        },
        ui: config.ui.clone(),
        input: config.input.clone(),
        obs: ObsView {
            enabled: config.obs.enabled,
            host: config.obs.host.clone(),
            port: config.obs.port,
            password_set: !config.obs.password.is_empty(),
            mic_input: config.obs.mic_input.clone(),
            webcam_scene: config.obs.webcam_scene.clone(),
            webcam_source: config.obs.webcam_source.clone(),
        },
        buttons: config.buttons.clone(),
    })
}

pub async fn save_config(
    State(state): State<Arc<AppState>>,
    Json(update): Json<ConfigUpdate>,
) -> Result<StatusCode, ApiError> {
    if update.server.port == 0 {
        return Err(ApiError::bad_request("port must be greater than 0"));
    }
    if update.obs.enabled && update.obs.port == 0 {
        return Err(ApiError::bad_request("OBS 端口必须大于 0"));
    }
    if !has_unique_button_ids(&update.buttons) {
        return Err(ApiError::bad_request("button ids must be unique"));
    }
    if !update.buttons.iter().all(|button| is_valid_color(&button.color)) {
        return Err(ApiError::bad_request(
            "button color must be empty or #RRGGBB",
        ));
    }

    let mut config = state.config.write().await;
    let new_config = Config {
        server: ServerConfig {
            bind: update.server.bind,
            port: update.server.port,
            auth_token: update
                .server
                .auth_token
                .unwrap_or_else(|| config.server.auth_token.clone()),
        },
        ui: update.ui,
        input: update.input,
        obs: ObsConfig {
            enabled: update.obs.enabled,
            host: update.obs.host,
            port: update.obs.port,
            password: update
                .obs
                .password
                .unwrap_or_else(|| config.obs.password.clone()),
            mic_input: update
                .obs
                .mic_input
                .unwrap_or_else(|| config.obs.mic_input.clone()),
            webcam_scene: update
                .obs
                .webcam_scene
                .unwrap_or_else(|| config.obs.webcam_scene.clone()),
            webcam_source: update
                .obs
                .webcam_source
                .unwrap_or_else(|| config.obs.webcam_source.clone()),
        },
        buttons: update.buttons,
    };

    if let Err(err) = new_config.save(&state.config_path) {
        tracing::error!(error = %err, "failed to save config");
        return Err(ApiError::internal("failed to save config"));
    }

    *config = new_config;
    drop(config);
    state.broadcast(ServerEvent::ConfigUpdated);

    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
pub struct RunPluginRequest {
    #[serde(default)]
    pub entry: String,
}

pub async fn list_plugins(State(state): State<Arc<AppState>>) -> Json<Vec<PluginInfo>> {
    Json(state.plugins.list())
}

pub async fn run_plugin(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    Json(request): Json<RunPluginRequest>,
) -> Result<StatusCode, ApiError> {
    let entry = if request.entry.trim().is_empty() {
        "on_press".to_string()
    } else {
        request.entry.trim().to_string()
    };

    if !state.plugins.contains(&id) {
        return Err(ApiError::bad_request(format!("unknown plugin: {id}")));
    }

    let obs = {
        let config = state.config.read().await;
        ObsClient::from_config(&config.obs)
    };
    let ctx = PluginContext::new(
        id.clone(),
        state.audio.clone(),
        state.media.clone(),
        state.input.clone(),
        obs,
    );
    let registry = state.plugins.clone();
    let plugin_id = id.clone();
    let entry_clone = entry.clone();

    let outcome = tokio::task::spawn_blocking(move || registry.call(&plugin_id, &entry_clone, ctx))
        .await
        .map_err(|err| ApiError::internal(format!("插件任务失败：{err}")))?;

    match outcome {
        Ok(()) => {
            publish_status(&state).await;
            Ok(StatusCode::NO_CONTENT)
        }
        Err(message) => {
            state.broadcast(ServerEvent::PluginError {
                plugin_id: id,
                message: message.clone(),
            });
            Err(ApiError::internal(message))
        }
    }
}

pub async fn obs_qr(body: Bytes) -> Result<Json<ObsQrInfo>, ApiError> {
    let text = crate::obs::decode_qr(&body).map_err(|err| ApiError::bad_request(err))?;
    let info = crate::obs::parse_obsws_uri(&text).ok_or_else(|| {
        ApiError::bad_request("无法识别的二维码内容，请使用 OBS「WebSocket 连接信息」中的二维码")
    })?;
    Ok(Json(info))
}

pub async fn obs_state(State(state): State<Arc<AppState>>) -> Json<serde_json::Value> {
    let (client, mic, scene, source) = {
        let config = state.config.read().await;
        (
            ObsClient::from_config(&config.obs),
            config.obs.mic_input.clone(),
            config.obs.webcam_scene.clone(),
            config.obs.webcam_source.clone(),
        )
    };
    let Some(client) = client else {
        return Json(serde_json::json!({ "available": false }));
    };

    let result = tokio::task::spawn_blocking(move || {
        client.state(
            (!mic.is_empty()).then_some(mic.as_str()),
            (!scene.is_empty()).then_some(scene.as_str()),
            (!source.is_empty()).then_some(source.as_str()),
        )
    })
    .await;

    match result {
        Ok(Ok(obs_state)) => Json(
            serde_json::to_value(obs_state)
                .unwrap_or_else(|_| serde_json::json!({ "available": false })),
        ),
        Ok(Err(err)) => {
            tracing::debug!(error = %err, "failed to read OBS state");
            Json(serde_json::json!({ "available": false }))
        }
        Err(err) => {
            tracing::debug!(error = %err, "failed to join OBS state task");
            Json(serde_json::json!({ "available": false }))
        }
    }
}

#[derive(Deserialize)]
pub struct PointerMoveRequest {
    pub dx: i32,
    pub dy: i32,
}

#[derive(Deserialize)]
pub struct PointerClickRequest {
    pub button: String,
}

#[derive(Deserialize)]
pub struct PointerScrollRequest {
    #[serde(default)]
    pub dx: i32,
    pub dy: i32,
}

#[derive(Deserialize)]
pub struct KeyPressRequest {
    pub key: String,
}

#[derive(Deserialize)]
pub struct TextInputRequest {
    pub text: String,
}

#[derive(Deserialize)]
pub struct LaunchAppRequest {
    pub app: String,
}

async fn run_input<F>(task: F) -> Result<(), ApiError>
where
    F: FnOnce() -> Result<(), PlatformError> + Send + 'static,
{
    tokio::task::spawn_blocking(task)
        .await
        .map_err(|err| ApiError::internal(err.to_string()))??;
    Ok(())
}

async fn require_trackpad(state: &AppState) -> Result<(), ApiError> {
    if !state.config.read().await.input.trackpad {
        return Err(ApiError::bad_request("触控板已在设置中关闭"));
    }
    Ok(())
}

async fn require_remote_text(state: &AppState) -> Result<(), ApiError> {
    if !state.config.read().await.input.remote_text {
        return Err(ApiError::bad_request("远程文本输入已在设置中关闭"));
    }
    Ok(())
}

pub async fn pointer_move(
    State(state): State<Arc<AppState>>,
    Json(request): Json<PointerMoveRequest>,
) -> Result<StatusCode, ApiError> {
    require_trackpad(state.as_ref()).await?;
    let input = state.input.clone();
    run_input(move || input.move_pointer(request.dx, request.dy)).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn pointer_click(
    State(state): State<Arc<AppState>>,
    Json(request): Json<PointerClickRequest>,
) -> Result<StatusCode, ApiError> {
    require_trackpad(state.as_ref()).await?;
    let input = state.input.clone();
    run_input(move || input.click(&request.button)).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn pointer_scroll(
    State(state): State<Arc<AppState>>,
    Json(request): Json<PointerScrollRequest>,
) -> Result<StatusCode, ApiError> {
    require_trackpad(state.as_ref()).await?;
    let input = state.input.clone();
    run_input(move || input.scroll(request.dx, request.dy)).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn keyboard_key(
    State(state): State<Arc<AppState>>,
    Json(request): Json<KeyPressRequest>,
) -> Result<StatusCode, ApiError> {
    let input = state.input.clone();
    run_input(move || input.press_key(&request.key)).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn keyboard_text(
    State(state): State<Arc<AppState>>,
    Json(request): Json<TextInputRequest>,
) -> Result<StatusCode, ApiError> {
    require_remote_text(state.as_ref()).await?;
    let input = state.input.clone();
    run_input(move || input.type_text(&request.text)).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn list_apps(
    State(state): State<Arc<AppState>>,
) -> Result<Json<InstalledAppsResponse>, ApiError> {
    let input = state.input.clone();
    let apps = tokio::task::spawn_blocking(move || input.list_apps())
        .await
        .map_err(|err| ApiError::internal(err.to_string()))??;
    Ok(Json(InstalledAppsResponse { apps }))
}

pub async fn launch_app(
    State(state): State<Arc<AppState>>,
    Json(request): Json<LaunchAppRequest>,
) -> Result<StatusCode, ApiError> {
    let input = state.input.clone();
    run_input(move || input.launch_app(&request.app)).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn publish_status(state: &AppState) -> StatusSnapshot {
    let snapshot = state.snapshot().await;
    state.broadcast(ServerEvent::Status(snapshot.clone()));
    snapshot
}

fn has_unique_button_ids(buttons: &[Button]) -> bool {
    let mut seen = HashSet::with_capacity(buttons.len());
    buttons.iter().all(|button| seen.insert(button.id.as_str()))
}

fn is_valid_color(color: &str) -> bool {
    color.is_empty()
        || (color.len() == 7
            && color.starts_with('#')
            && color[1..].bytes().all(|byte| byte.is_ascii_hexdigit()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{ButtonSize, MediaCommand};

    fn button(id: &str) -> Button {
        Button {
            id: id.to_string(),
            label: id.to_string(),
            icon: String::new(),
            color: String::new(),
            size: ButtonSize::Medium,
            visible: true,
            action: crate::config::Action::Media {
                command: MediaCommand::PlayPause,
            },
        }
    }

    #[test]
    fn duplicate_button_ids_are_rejected() {
        assert!(!has_unique_button_ids(&[button("a"), button("a")]));
        assert!(has_unique_button_ids(&[button("a"), button("b")]));
        assert!(has_unique_button_ids(&[]));
    }

    #[test]
    fn qr_png_has_png_signature() {
        let png = render_qr_png("http://192.168.1.10:8765/").unwrap();
        assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));
        assert!(png.len() > 200);
    }

    #[test]
    fn button_colors_are_validated() {
        assert!(is_valid_color(""));
        assert!(is_valid_color("#4f9cf9"));
        assert!(!is_valid_color("red"));
        assert!(!is_valid_color("#fff"));
        assert!(!is_valid_color("#gggggg"));
    }
}
