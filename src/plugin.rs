use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use rhai::{AST, Dynamic, Engine, EvalAltResult, Position, Scope};
use serde_json::json;

use crate::obs::ObsClient;
use crate::platform::{AudioController, InputController, MediaController};

#[derive(Debug, Clone, serde::Serialize)]
pub struct PluginInfo {
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: String,
    pub functions: Vec<String>,
}

/// 暴露给 Rhai 脚本的宿主上下文，只包含白名单能力，脚本无法直接访问文件/网络/进程。
#[derive(Clone)]
pub struct PluginContext {
    plugin_id: String,
    audio: Arc<dyn AudioController>,
    media: Arc<dyn MediaController>,
    input: Arc<dyn InputController>,
    obs: Option<ObsClient>,
}

impl PluginContext {
    pub fn new(
        plugin_id: String,
        audio: Arc<dyn AudioController>,
        media: Arc<dyn MediaController>,
        input: Arc<dyn InputController>,
        obs: Option<ObsClient>,
    ) -> Self {
        Self {
            plugin_id,
            audio,
            media,
            input,
            obs,
        }
    }

    fn log(&self, msg: &str) {
        tracing::info!(plugin = %self.plugin_id, "{msg}");
    }

    fn volume_set(&self, level: i64) -> Result<(), String> {
        self.audio
            .set_master_volume(level.clamp(0, 100) as u8)
            .map_err(|err| err.to_string())
    }

    fn volume_change(&self, delta: i64) -> Result<(), String> {
        self.audio
            .change_master_volume(delta as i32)
            .map(|_| ())
            .map_err(|err| err.to_string())
    }

    fn volume_mute_toggle(&self) -> Result<(), String> {
        self.audio
            .toggle_mute()
            .map(|_| ())
            .map_err(|err| err.to_string())
    }

    fn media_play_pause(&self) -> Result<(), String> {
        self.media.play_pause().map_err(|err| err.to_string())
    }

    fn media_next(&self) -> Result<(), String> {
        self.media.next().map_err(|err| err.to_string())
    }

    fn media_prev(&self) -> Result<(), String> {
        self.media.prev().map_err(|err| err.to_string())
    }

    fn media_stop(&self) -> Result<(), String> {
        self.media.stop().map_err(|err| err.to_string())
    }

    fn launch_app(&self, app: &str) -> Result<(), String> {
        self.input.launch_app(app).map_err(|err| err.to_string())
    }

    /// 暂停当前脚本；单次最多 10 秒，避免长时间占用插件线程。
    fn sleep(&self, millis: i64) {
        let millis = millis.clamp(0, 10_000) as u64;
        std::thread::sleep(std::time::Duration::from_millis(millis));
    }

    fn obs_available(&self) -> bool {
        self.obs.is_some()
    }

    fn obs_client(&self) -> Result<&ObsClient, String> {
        self.obs.as_ref().ok_or_else(|| {
            "OBS 未启用：请在设置页开启 OBS 并填写地址/端口/密码".to_string()
        })
    }

    fn obs_call(&self, request_type: &str, data: serde_json::Value) -> Result<(), String> {
        self.obs_client()?
            .call(request_type, data)
            .map(|_| ())
            .map_err(|err| err.to_string())
    }

    fn obs_start_stream(&self) -> Result<(), String> {
        self.obs_call("StartStream", json!({}))
    }

    fn obs_stop_stream(&self) -> Result<(), String> {
        self.obs_call("StopStream", json!({}))
    }

    fn obs_start_record(&self) -> Result<(), String> {
        self.obs_call("StartRecord", json!({}))
    }

    fn obs_stop_record(&self) -> Result<(), String> {
        self.obs_call("StopRecord", json!({}))
    }

    fn obs_start_replay_buffer(&self) -> Result<(), String> {
        self.obs_call("StartReplayBuffer", json!({}))
    }

    fn obs_stop_replay_buffer(&self) -> Result<(), String> {
        self.obs_call("StopReplayBuffer", json!({}))
    }

    fn obs_save_replay_buffer(&self) -> Result<(), String> {
        self.obs_call("SaveReplayBuffer", json!({}))
    }

    fn obs_set_scene(&self, scene: &str) -> Result<(), String> {
        self.obs_call("SetCurrentProgramScene", json!({ "sceneName": scene }))
    }

    fn obs_trigger_transition(&self) -> Result<(), String> {
        self.obs_call("TriggerStudioModeTransition", json!({}))
    }

    fn obs_set_input_mute(&self, input: &str, muted: bool) -> Result<(), String> {
        self.obs_call("SetInputMute", json!({ "inputName": input, "inputMuted": muted }))
    }

    fn obs_toggle_input_mute(&self, input: &str) -> Result<(), String> {
        self.obs_call("ToggleInputMute", json!({ "inputName": input }))
    }

    fn obs_set_input_volume(&self, input: &str, db: f64) -> Result<(), String> {
        self.obs_call(
            "SetInputVolume",
            json!({ "inputName": input, "inputVolumeDb": db }),
        )
    }

    fn obs_set_source_visible(
        &self,
        scene: &str,
        source: &str,
        visible: bool,
    ) -> Result<(), String> {
        self.obs_client()?
            .set_source_visible(scene, source, visible)
            .map_err(|err| err.to_string())
    }

    fn obs_toggle_source_visible(&self, scene: &str, source: &str) -> Result<(), String> {
        self.obs_client()?
            .toggle_source_visible(scene, source)
            .map_err(|err| err.to_string())
    }
}

fn eval_err(message: String) -> Box<EvalAltResult> {
    Box::new(EvalAltResult::ErrorRuntime(message.into(), Position::NONE))
}

fn build_engine() -> Engine {
    let mut engine = Engine::new();
    engine.set_max_operations(100_000);
    engine.set_max_string_size(4096);
    engine.set_max_array_size(256);
    engine.set_max_map_size(64);
    engine.set_max_call_levels(16);

    engine.register_type_with_name::<PluginContext>("PluginCtx");

    // 日志与流程控制
    engine.register_fn("log", |ctx: &mut PluginContext, msg: String| ctx.log(&msg));
    engine.register_fn("sleep", |ctx: &mut PluginContext, millis: i64| {
        ctx.sleep(millis)
    });

    // 音量 / 静音 / 媒体
    engine.register_fn(
        "volume_set",
        |ctx: &mut PluginContext, level: i64| -> Result<(), Box<EvalAltResult>> {
            ctx.volume_set(level).map_err(eval_err)
        },
    );
    engine.register_fn(
        "volume_change",
        |ctx: &mut PluginContext, delta: i64| -> Result<(), Box<EvalAltResult>> {
            ctx.volume_change(delta).map_err(eval_err)
        },
    );
    engine.register_fn(
        "volume_mute_toggle",
        |ctx: &mut PluginContext| -> Result<(), Box<EvalAltResult>> {
            ctx.volume_mute_toggle().map_err(eval_err)
        },
    );
    engine.register_fn(
        "media_play_pause",
        |ctx: &mut PluginContext| -> Result<(), Box<EvalAltResult>> {
            ctx.media_play_pause().map_err(eval_err)
        },
    );
    engine.register_fn(
        "media_next",
        |ctx: &mut PluginContext| -> Result<(), Box<EvalAltResult>> {
            ctx.media_next().map_err(eval_err)
        },
    );
    engine.register_fn(
        "media_prev",
        |ctx: &mut PluginContext| -> Result<(), Box<EvalAltResult>> {
            ctx.media_prev().map_err(eval_err)
        },
    );
    engine.register_fn(
        "media_stop",
        |ctx: &mut PluginContext| -> Result<(), Box<EvalAltResult>> {
            ctx.media_stop().map_err(eval_err)
        },
    );

    // 应用启动：支持显示名、文件名、bundle id 或完整路径
    engine.register_fn(
        "launch_app",
        |ctx: &mut PluginContext, app: String| -> Result<(), Box<EvalAltResult>> {
            ctx.launch_app(&app).map_err(eval_err)
        },
    );

    // OBS
    engine.register_fn("obs_available", |ctx: &mut PluginContext| ctx.obs_available());
    engine.register_fn(
        "obs_start_stream",
        |ctx: &mut PluginContext| -> Result<(), Box<EvalAltResult>> {
            ctx.obs_start_stream().map_err(eval_err)
        },
    );
    engine.register_fn(
        "obs_stop_stream",
        |ctx: &mut PluginContext| -> Result<(), Box<EvalAltResult>> {
            ctx.obs_stop_stream().map_err(eval_err)
        },
    );
    engine.register_fn(
        "obs_start_record",
        |ctx: &mut PluginContext| -> Result<(), Box<EvalAltResult>> {
            ctx.obs_start_record().map_err(eval_err)
        },
    );
    engine.register_fn(
        "obs_stop_record",
        |ctx: &mut PluginContext| -> Result<(), Box<EvalAltResult>> {
            ctx.obs_stop_record().map_err(eval_err)
        },
    );
    engine.register_fn(
        "obs_start_replay_buffer",
        |ctx: &mut PluginContext| -> Result<(), Box<EvalAltResult>> {
            ctx.obs_start_replay_buffer().map_err(eval_err)
        },
    );
    engine.register_fn(
        "obs_stop_replay_buffer",
        |ctx: &mut PluginContext| -> Result<(), Box<EvalAltResult>> {
            ctx.obs_stop_replay_buffer().map_err(eval_err)
        },
    );
    engine.register_fn(
        "obs_save_replay_buffer",
        |ctx: &mut PluginContext| -> Result<(), Box<EvalAltResult>> {
            ctx.obs_save_replay_buffer().map_err(eval_err)
        },
    );
    engine.register_fn(
        "obs_set_scene",
        |ctx: &mut PluginContext, scene: String| -> Result<(), Box<EvalAltResult>> {
            ctx.obs_set_scene(&scene).map_err(eval_err)
        },
    );
    engine.register_fn(
        "obs_trigger_transition",
        |ctx: &mut PluginContext| -> Result<(), Box<EvalAltResult>> {
            ctx.obs_trigger_transition().map_err(eval_err)
        },
    );
    engine.register_fn(
        "obs_set_input_mute",
        |ctx: &mut PluginContext, input: String, muted: bool| -> Result<(), Box<EvalAltResult>> {
            ctx.obs_set_input_mute(&input, muted).map_err(eval_err)
        },
    );
    engine.register_fn(
        "obs_toggle_input_mute",
        |ctx: &mut PluginContext, input: String| -> Result<(), Box<EvalAltResult>> {
            ctx.obs_toggle_input_mute(&input).map_err(eval_err)
        },
    );
    engine.register_fn(
        "obs_set_input_volume",
        |ctx: &mut PluginContext, input: String, db: i64| -> Result<(), Box<EvalAltResult>> {
            ctx.obs_set_input_volume(&input, db as f64).map_err(eval_err)
        },
    );
    engine.register_fn(
        "obs_set_input_volume",
        |ctx: &mut PluginContext, input: String, db: f64| -> Result<(), Box<EvalAltResult>> {
            ctx.obs_set_input_volume(&input, db).map_err(eval_err)
        },
    );
    engine.register_fn(
        "obs_set_source_visible",
        |ctx: &mut PluginContext,
         scene: String,
         source: String,
         visible: bool|
         -> Result<(), Box<EvalAltResult>> {
            ctx.obs_set_source_visible(&scene, &source, visible)
                .map_err(eval_err)
        },
    );
    engine.register_fn(
        "obs_toggle_source_visible",
        |ctx: &mut PluginContext, scene: String, source: String| -> Result<(), Box<EvalAltResult>> {
            ctx.obs_toggle_source_visible(&scene, &source)
                .map_err(eval_err)
        },
    );

    engine
}

struct LoadedPlugin {
    info: PluginInfo,
    ast: AST,
}

pub struct PluginRegistry {
    engine: Arc<Engine>,
    plugins: HashMap<String, LoadedPlugin>,
}

impl PluginRegistry {
    pub fn load(dir: &Path) -> Self {
        let mut engine = build_engine();
        let mut plugins = HashMap::new();
        match std::fs::read_dir(dir) {
            Ok(entries) => {
                for entry in entries.flatten() {
                    let path = entry.path();
                    if path.extension().and_then(|ext| ext.to_str()) != Some("rhai") {
                        continue;
                    }
                    let source = match std::fs::read_to_string(&path) {
                        Ok(source) => source,
                        Err(err) => {
                            tracing::warn!(path = %path.display(), error = %err, "failed to read plugin");
                            continue;
                        }
                    };
                    let info = parse_metadata(&path, &source);
                    match engine.compile(&source) {
                        Ok(ast) => {
                            tracing::info!(id = %info.id, path = %path.display(), "plugin loaded");
                            plugins.insert(info.id.clone(), LoadedPlugin { info, ast });
                        }
                        Err(err) => {
                            tracing::warn!(path = %path.display(), error = %err, "plugin compile failed");
                        }
                    }
                }
            }
            Err(err) => tracing::warn!(dir = %dir.display(), error = %err, "plugin directory unavailable"),
        }
        Self {
            engine: Arc::new(engine),
            plugins,
        }
    }

    pub fn len(&self) -> usize {
        self.plugins.len()
    }

    pub fn list(&self) -> Vec<PluginInfo> {
        let mut infos: Vec<PluginInfo> = self.plugins.values().map(|p| p.info.clone()).collect();
        infos.sort_by(|a, b| a.id.cmp(&b.id));
        infos
    }

    pub fn contains(&self, id: &str) -> bool {
        self.plugins.contains_key(id)
    }

    pub fn call(&self, id: &str, entry: &str, ctx: PluginContext) -> Result<(), String> {
        let plugin = self
            .plugins
            .get(id)
            .ok_or_else(|| format!("插件不存在：{id}"))?;
        let mut scope = Scope::new();
        self.engine
            .call_fn::<Dynamic>(&mut scope, &plugin.ast, entry, (ctx,))
            .map(|_| ())
            .map_err(|err| err.to_string())
    }
}

fn parse_metadata(path: &Path, source: &str) -> PluginInfo {
    let mut id = path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("plugin")
        .to_string();
    let mut name = id.clone();
    let mut version = String::new();
    let mut description = String::new();
    let mut functions = Vec::new();

    for raw in source.lines() {
        let line = raw.trim();
        if let Some(rest) = line.strip_prefix("//") {
            let rest = rest.trim();
            if let Some(meta) = rest.strip_prefix('@') {
                if let Some((key, value)) = meta.split_once(':') {
                    let value = value.trim().to_string();
                    match key.trim() {
                        "id" => id = value,
                        "name" => name = value,
                        "version" => version = value,
                        "description" => description = value,
                        _ => {}
                    }
                }
            }
        } else if let Some(rest) = line.strip_prefix("fn ") {
            if let Some(fn_name) = rest.split('(').next() {
                let fn_name = fn_name.trim();
                if !fn_name.is_empty() {
                    functions.push(fn_name.to_string());
                }
            }
        }
    }

    PluginInfo {
        id,
        name,
        version,
        description,
        functions,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::mock::MockBackend;
    use crate::platform::AudioController;

    fn context() -> PluginContext {
        let backend = Arc::new(MockBackend::new());
        PluginContext::new(
            "test".to_string(),
            backend.clone(),
            backend.clone(),
            backend,
            None,
        )
    }

    #[test]
    fn parses_metadata_and_functions() {
        let source = "// @id: obs\n// @name: OBS 控制\n// @version: 1.0.0\n// @description: 测试\nfn on_press(ctx) { }\nfn stop(ctx) { }\n";
        let info = parse_metadata(Path::new("ignored.rhai"), source);
        assert_eq!(info.id, "obs");
        assert_eq!(info.name, "OBS 控制");
        assert_eq!(info.version, "1.0.0");
        assert_eq!(info.description, "测试");
        assert_eq!(info.functions, vec!["on_press", "stop"]);
    }

    #[test]
    fn script_can_call_volume_functions() {
        let engine = build_engine();
        let ast = engine
            .compile("fn on_press(ctx) { ctx.volume_set(10); ctx.volume_change(5); }")
            .unwrap();
        let backend = Arc::new(MockBackend::new());
        let ctx = PluginContext::new(
            "test".to_string(),
            backend.clone(),
            backend.clone(),
            backend.clone(),
            None,
        );
        let mut scope = Scope::new();
        engine
            .call_fn::<Dynamic>(&mut scope, &ast, "on_press", (ctx,))
            .unwrap();
        assert_eq!(backend.get_master_volume().unwrap(), 15);
    }

    #[test]
    fn script_supports_control_flow_and_sleep() {
        let engine = build_engine();
        let ast = engine
            .compile(
                r#"
fn announce(ctx, msg) {
    ctx.log(msg);
}

fn on_press(ctx) {
    let total = 0;
    for i in 0..3 {
        if i % 2 == 0 {
            total += i;
        } else {
            total += 10;
        }
    }
    let n = 0;
    while n < 2 {
        n += 1;
    }
    ctx.sleep(1);
    announce(ctx, "total = " + total);
}
"#,
            )
            .unwrap();
        let mut scope = Scope::new();
        engine
            .call_fn::<Dynamic>(&mut scope, &ast, "on_press", (context(),))
            .unwrap();
    }

    #[test]
    fn script_can_launch_app() {
        let engine = build_engine();
        let ast = engine
            .compile("fn on_press(ctx) { ctx.launch_app(\"IINA\"); }")
            .unwrap();
        let mut scope = Scope::new();
        engine
            .call_fn::<Dynamic>(&mut scope, &ast, "on_press", (context(),))
            .unwrap();
    }

    #[test]
    fn obs_call_without_config_reports_error() {
        let engine = build_engine();
        let ast = engine
            .compile("fn on_press(ctx) { ctx.obs_start_stream(); }")
            .unwrap();
        let mut scope = Scope::new();
        let err = engine
            .call_fn::<Dynamic>(&mut scope, &ast, "on_press", (context(),))
            .unwrap_err();
        assert!(err.to_string().contains("OBS"));
    }

    #[test]
    fn operation_limit_blocks_infinite_loop() {
        let engine = build_engine();
        let ast = engine
            .compile("fn on_press(ctx) { let i = 0; while true { i += 1; } }")
            .unwrap();
        let mut scope = Scope::new();
        assert!(engine
            .call_fn::<Dynamic>(&mut scope, &ast, "on_press", (context(),))
            .is_err());
    }
}
