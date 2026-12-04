// @id: obs
// @name: OBS 控制
// @version: 1.1.0
// @description: 通过 obs-websocket 控制推流/录像/场景/音频/源显隐
//
// 场景名与输入源名按你本机 OBS 配置填写：
//   场景「场景」；麦克风「麦克风/Aux」；摄像头「me」；屏幕「macOS 屏幕采集」。
// 若在 OBS 中改名，请同步修改下面的字符串。

// —— 推流 ——
fn start_stream(ctx) {
    ctx.obs_start_stream();
    ctx.log("OBS：开始推流");
}

fn stop_stream(ctx) {
    ctx.obs_stop_stream();
    ctx.log("OBS：停止推流");
}

// —— 录像 ——
fn start_record(ctx) {
    ctx.obs_start_record();
    ctx.log("OBS：开始录像");
}

fn stop_record(ctx) {
    ctx.obs_stop_record();
    ctx.log("OBS：停止录像");
}

// —— 回放缓存 ——
fn start_replay(ctx) {
    ctx.obs_start_replay_buffer();
    ctx.log("OBS：开启回放缓存");
}

fn stop_replay(ctx) {
    ctx.obs_stop_replay_buffer();
}

fn save_replay(ctx) {
    ctx.obs_save_replay_buffer();
    ctx.log("OBS：保存回放");
}

// —— 场景 ——
fn scene_main(ctx) {
    ctx.obs_set_scene("场景");
    ctx.log("OBS：切换到 场景");
}

// —— 转场（需开启工作室模式）——
fn transition(ctx) {
    ctx.obs_trigger_transition();
}

// —— 麦克风 ——
fn toggle_mic(ctx) {
    ctx.obs_toggle_input_mute("麦克风/Aux");
}

fn mic_on(ctx) {
    ctx.obs_set_input_mute("麦克风/Aux", false);
    ctx.log("OBS：麦克风开启");
}

fn mic_off(ctx) {
    ctx.obs_set_input_mute("麦克风/Aux", true);
    ctx.log("OBS：麦克风静音");
}

// —— 源显隐 ——
fn toggle_webcam(ctx) {
    ctx.obs_toggle_source_visible("场景", "me");
}

fn toggle_screen(ctx) {
    ctx.obs_toggle_source_visible("场景", "macOS 屏幕采集");
}
