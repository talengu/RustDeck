use std::net::TcpStream;

use base64::Engine as _;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use tungstenite::{Message, WebSocket, connect, stream::MaybeTlsStream};

use crate::config::ObsConfig;

type Socket = WebSocket<MaybeTlsStream<TcpStream>>;

#[derive(Debug, thiserror::Error)]
pub enum ObsError {
    #[error("无法连接 OBS WebSocket：{0}")]
    Transport(#[from] tungstenite::Error),
    #[error("OBS 协议错误：{0}")]
    Protocol(String),
    #[error("OBS 请求失败：{0}")]
    Request(String),
}

/// obs-websocket v5 客户端。每次调用建立一条短连接（按钮触发频率低，够用且避免长连接失效）。
#[derive(Clone)]
pub struct ObsClient {
    host: String,
    port: u16,
    password: String,
}

impl ObsClient {
    pub fn from_config(config: &ObsConfig) -> Option<Self> {
        config.enabled.then(|| Self {
            host: config.host.clone(),
            port: config.port,
            password: config.password.clone(),
        })
    }

    pub fn call(&self, request_type: &str, data: Value) -> Result<Value, ObsError> {
        let mut session = ObsSession::connect(&self.host, self.port, &self.password)?;
        session.request(request_type, data)
    }

    /// 设置某个场景下源的可见性（先解析 sceneItemId）。
    pub fn set_source_visible(
        &self,
        scene: &str,
        source: &str,
        visible: bool,
    ) -> Result<(), ObsError> {
        let mut session = ObsSession::connect(&self.host, self.port, &self.password)?;
        let scene_item_id = session.scene_item_id(scene, source)?;
        session.request(
            "SetSceneItemEnabled",
            json!({
                "sceneName": scene,
                "sceneItemId": scene_item_id,
                "sceneItemEnabled": visible,
            }),
        )?;
        Ok(())
    }

    /// 切换某个场景下源的可见性。
    pub fn toggle_source_visible(&self, scene: &str, source: &str) -> Result<(), ObsError> {
        let mut session = ObsSession::connect(&self.host, self.port, &self.password)?;
        let scene_item_id = session.scene_item_id(scene, source)?;
        let state = session.request(
            "GetSceneItemEnabled",
            json!({ "sceneName": scene, "sceneItemId": scene_item_id }),
        )?;
        let enabled = state["sceneItemEnabled"].as_bool().unwrap_or(false);
        session.request(
            "SetSceneItemEnabled",
            json!({
                "sceneName": scene,
                "sceneItemId": scene_item_id,
                "sceneItemEnabled": !enabled,
            }),
        )?;
        Ok(())
    }

    /// 查询 OBS 实时状态（单条连接内完成多次请求）。
    pub fn state(
        &self,
        mic_input: Option<&str>,
        webcam_scene: Option<&str>,
        webcam_source: Option<&str>,
    ) -> Result<ObsState, ObsError> {
        let mut session = ObsSession::connect(&self.host, self.port, &self.password)?;

        let stream = session.request("GetStreamStatus", json!({}))?;
        let record = session.request("GetRecordStatus", json!({}))?;
        let replay = session
            .request("GetReplayBufferStatus", json!({}))
            .ok()
            .and_then(|value| value["outputActive"].as_bool())
            .unwrap_or(false);
        let scene = session
            .request("GetSceneList", json!({}))
            .ok()
            .and_then(|value| value["currentProgramSceneName"].as_str().map(str::to_string));

        let mut mic_muted = None;
        if let Some(name) = mic_input.filter(|name| !name.is_empty()) {
            mic_muted = session
                .request("GetInputMute", json!({ "inputName": name }))
                .ok()
                .and_then(|value| value["inputMuted"].as_bool());
        }

        let mut webcam_visible = None;
        if let (Some(scene_name), Some(source_name)) = (
            webcam_scene.filter(|name| !name.is_empty()),
            webcam_source.filter(|name| !name.is_empty()),
        ) {
            if let Ok(scene_item_id) = session.scene_item_id(scene_name, source_name) {
                webcam_visible = session
                    .request(
                        "GetSceneItemEnabled",
                        json!({ "sceneName": scene_name, "sceneItemId": scene_item_id }),
                    )
                    .ok()
                    .and_then(|value| value["sceneItemEnabled"].as_bool());
            }
        }

        Ok(ObsState {
            available: true,
            streaming: stream["outputActive"].as_bool().unwrap_or(false),
            recording: record["outputActive"].as_bool().unwrap_or(false),
            replay,
            mic_muted,
            webcam_visible,
            scene,
        })
    }
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct ObsState {
    pub available: bool,
    pub streaming: bool,
    pub recording: bool,
    pub replay: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mic_muted: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub webcam_visible: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scene: Option<String>,
}

struct ObsSession {
    socket: Socket,
}

impl ObsSession {
    fn connect(host: &str, port: u16, password: &str) -> Result<Self, ObsError> {
        let url = format!("ws://{host}:{port}");
        let (mut socket, _response) = connect(url.as_str())?;

        let hello = read_json(&mut socket)?;
        if hello["op"].as_i64() != Some(0) {
            return Err(ObsError::Protocol(format!(
                "期望 Hello(op=0)，实际 op={}",
                hello["op"]
            )));
        }

        let mut identify = json!({ "rpcVersion": 1 });
        if let Some(auth) = hello["d"]["authentication"].as_object() {
            let salt = auth.get("salt").and_then(Value::as_str).unwrap_or("");
            let challenge = auth
                .get("challenge")
                .and_then(Value::as_str)
                .unwrap_or("");
            identify["authentication"] = json!(auth_string(password, salt, challenge));
        }
        send_json(&mut socket, json!({ "op": 1, "d": identify }))?;

        let identified = read_json(&mut socket)?;
        if identified["op"].as_i64() != Some(2) {
            return Err(ObsError::Protocol(format!(
                "认证失败或未识别（op={}）",
                identified["op"]
            )));
        }

        Ok(Self { socket })
    }

    fn scene_item_id(&mut self, scene: &str, source: &str) -> Result<i64, ObsError> {
        let id = self.request(
            "GetSceneItemId",
            json!({ "sceneName": scene, "sourceName": source }),
        )?;
        id["sceneItemId"]
            .as_i64()
            .ok_or_else(|| ObsError::Protocol("响应缺少 sceneItemId".to_string()))
    }

    fn request(&mut self, request_type: &str, data: Value) -> Result<Value, ObsError> {
        let request_id = "1";
        send_json(
            &mut self.socket,
            json!({
                "op": 6,
                "d": {
                    "requestType": request_type,
                    "requestId": request_id,
                    "requestData": data,
                }
            }),
        )?;

        loop {
            let message = read_json(&mut self.socket)?;
            if message["op"].as_i64() != Some(7) {
                // 事件(op=5) 等其他消息，忽略并继续等待响应
                continue;
            }
            if message["d"]["requestId"].as_str() != Some(request_id) {
                continue;
            }
            let status = &message["d"]["requestStatus"];
            if status["result"].as_bool() == Some(true) {
                return Ok(message["d"]
                    .get("responseData")
                    .cloned()
                    .unwrap_or(Value::Null));
            }
            let comment = status["comment"].as_str().unwrap_or("request failed");
            let code = status["code"].as_i64().unwrap_or(0);
            return Err(ObsError::Request(format!("{comment} (code {code})")));
        }
    }
}

fn send_json(socket: &mut Socket, value: Value) -> Result<(), ObsError> {
    socket.send(Message::Text(value.to_string().into()))?;
    Ok(())
}

fn read_json(socket: &mut Socket) -> Result<Value, ObsError> {
    loop {
        match socket.read()? {
            Message::Text(text) => {
                return serde_json::from_str(text.as_str())
                    .map_err(|err| ObsError::Protocol(err.to_string()));
            }
            Message::Close(_) => return Err(ObsError::Protocol("连接已关闭".to_string())),
            _ => continue,
        }
    }
}

/// obs-websocket 密码认证：
/// secret = base64(sha256(password + salt))
/// auth   = base64(sha256(secret + challenge))
pub fn auth_string(password: &str, salt: &str, challenge: &str) -> String {
    let secret = sha256_base64(&format!("{password}{salt}"));
    sha256_base64(&format!("{secret}{challenge}"))
}

fn sha256_base64(input: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(input.as_bytes());
    base64::engine::general_purpose::STANDARD.encode(hasher.finalize())
}

/// 二维码识别的结果（来自 OBS「连接信息」二维码）。
#[derive(Debug, Clone, serde::Serialize)]
pub struct ObsQrInfo {
    pub host: String,
    pub port: u16,
    pub password: String,
}

/// 从图片字节中识别并解码二维码，返回其文本内容。
pub fn decode_qr(bytes: &[u8]) -> Result<String, String> {
    let image = image::load_from_memory(bytes).map_err(|err| format!("图片解析失败：{err}"))?;
    let luma = image.to_luma8();
    let (width, height) = luma.dimensions();
    let mut prepared = rqrr::PreparedImage::prepare_from_greyscale(
        width as usize,
        height as usize,
        |x, y| luma.get_pixel(x as u32, y as u32)[0],
    );
    let grids = prepared.detect_grids();
    for grid in grids {
        if let Ok((_meta, content)) = grid.decode() {
            return Ok(content);
        }
    }
    Err("未在图片中识别到二维码".to_string())
}

/// 解析 OBS 连接二维码内容：`obsws://<host>:<port>/<password>`。
pub fn parse_obsws_uri(text: &str) -> Option<ObsQrInfo> {
    let text = text.trim();
    let rest = text
        .strip_prefix("obsws://")
        .or_else(|| text.strip_prefix("obswebsocket://"))?;
    let (host_port, password) = match rest.split_once('/') {
        Some((host_port, password)) => (host_port, password.to_string()),
        None => (rest, String::new()),
    };
    if host_port.is_empty() {
        return None;
    }
    let (host, port) = match host_port.rsplit_once(':') {
        Some((host, port)) => (host.to_string(), port.parse::<u16>().ok()?),
        None => (host_port.to_string(), 4455),
    };
    if host.is_empty() {
        return None;
    }
    Some(ObsQrInfo {
        host,
        port,
        password,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{
        Router,
        extract::ws::{Message as WsMessage, WebSocket, WebSocketUpgrade},
        response::IntoResponse,
        routing::get,
    };

    #[test]
    fn auth_string_matches_reference() {
        // 期望值由 Python hashlib 独立计算
        assert_eq!(
            auth_string("secret", "salt123", "challenge456"),
            "xgzgHJ5CaCNvrzkqxH6D2xMsV17ODXfIyB12Cj4aV1o="
        );
        assert_eq!(
            auth_string("super-secret", "abc", "def"),
            "Ytw2Y40B3Qqfxao4/fulWaG8L2GVBWtcMZrpUTusp/g="
        );
    }

    #[test]
    fn parses_obsws_uri() {
        let info = parse_obsws_uri("obsws://192.168.5.100:4455/waUJn7JzFD8VxTcY").unwrap();
        assert_eq!(info.host, "192.168.5.100");
        assert_eq!(info.port, 4455);
        assert_eq!(info.password, "waUJn7JzFD8VxTcY");

        let no_password = parse_obsws_uri("obsws://127.0.0.1:4455/").unwrap();
        assert_eq!(no_password.port, 4455);
        assert_eq!(no_password.password, "");

        assert!(parse_obsws_uri("https://example.com").is_none());
    }

    async fn mock_obs(mut socket: WebSocket) {
        let hello = json!({
            "op": 0,
            "d": {
                "obsWebSocketVersion": "5.5.2",
                "rpcVersion": 1,
                "authentication": { "challenge": "challenge456", "salt": "salt123" }
            }
        });
        socket
            .send(WsMessage::Text(hello.to_string().into()))
            .await
            .unwrap();

        // 校验 Identify 携带正确认证
        if let Some(Ok(WsMessage::Text(text))) = socket.recv().await {
            let identify: Value = serde_json::from_str(text.as_str()).unwrap();
            assert_eq!(identify["op"], 1);
            assert_eq!(
                identify["d"]["authentication"],
                auth_string("secret", "salt123", "challenge456")
            );
            let identified = json!({ "op": 2, "d": { "negotiatedRpcVersion": 1 } });
            socket
                .send(WsMessage::Text(identified.to_string().into()))
                .await
                .unwrap();
        }

        // 响应第一个请求
        if let Some(Ok(WsMessage::Text(text))) = socket.recv().await {
            let request: Value = serde_json::from_str(text.as_str()).unwrap();
            assert_eq!(request["op"], 6);
            let response = json!({
                "op": 7,
                "d": {
                    "requestType": request["d"]["requestType"],
                    "requestId": request["d"]["requestId"],
                    "requestStatus": { "result": true, "code": 100 },
                    "responseData": { "ok": true }
                }
            });
            socket
                .send(WsMessage::Text(response.to_string().into()))
                .await
                .unwrap();
        }
    }

    async fn handler(ws: WebSocketUpgrade) -> impl IntoResponse {
        ws.on_upgrade(mock_obs)
    }

    #[tokio::test]
    async fn handshake_auth_and_request_succeed() {
        let app = Router::new().route("/", get(handler));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let client = ObsClient {
            host: "127.0.0.1".to_string(),
            port,
            password: "secret".to_string(),
        };
        let result = tokio::task::spawn_blocking(move || client.call("StartStream", json!({})))
            .await
            .unwrap();
        let data = result.unwrap();
        assert_eq!(data["ok"], true);
    }
}
