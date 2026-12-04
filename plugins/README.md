# Rhai 插件脚本开发说明

> 应用内置 Wiki 也提供同一份插件文档与按钮功能说明：<http://127.0.0.1:8765/wiki>。

RustDeck 的插件是 [Rhai](https://rhai.rs/) 脚本（`.rhai`），无需重新编译 Rust 即可扩展功能。脚本运行在沙箱中，只能调用下列白名单能力，**不能**直接访问文件、网络或进程。

## 1. 目录与加载

- 启动时扫描插件目录下的所有 `*.rhai` 文件并编译。
- 插件目录解析顺序：优先 `可执行文件同目录/plugins/`，不存在时回退到 `当前工作目录/plugins/`。
  - 开发态（`cargo run` 或 `target/debug/rustdeck`）通常是工程根目录下的 `plugins/`。
- 脚本在**启动时一次性加载并缓存 AST**。修改或新增脚本后需**重启 RustDeck** 才生效，当前不支持热重载。
- 编译失败的脚本会被跳过并打印 warning，不影响其它脚本。

## 2. 文件结构与元数据

在文件顶部用注释声明元数据：

```rhai
// @id: meeting
// @name: 会议模式
// @version: 1.0.0
// @description: 一键静音、隐藏摄像头并切场景
```

| 字段 | 说明 | 缺省 |
|---|---|---|
| `@id` | 插件唯一标识，按钮通过它引用插件 | 文件名词干（如 `meeting.rhai` → `meeting`） |
| `@name` | 显示名称 | 同 `id` |
| `@version` | 版本号 | 空 |
| `@description` | 描述 | 空 |

入口函数无需声明，`fn 名称(` 开头的函数会被自动收集，并可通过 `GET /api/plugins` 查看。

## 3. 入口函数约定

```rhai
fn 入口名(ctx) {
    // ctx 是唯一的上下文参数，名称可自定义
}
```

- 每个入口必须**恰好一个参数**（即 `ctx`），调用时由宿主注入。
- 返回值会被忽略；执行出错会把错误信息返回给调用方（前端以红色 toast 展示）。
- 一个文件可定义多个入口，按钮通过 `entry` 选择具体函数。

## 4. 可用的 `ctx.*` 能力

> 注意：在 Rhai 中以方法形式调用，例如 `ctx.volume_set(30);`。参数中的场景名、输入源名必须与 OBS 中的**实际名称**一致。

### 日志与等待

| 函数 | 说明 |
|---|---|
| `ctx.log(msg)` | 输出一条 INFO 日志（带插件 id） |
| `ctx.sleep(ms)` | 暂停脚本指定毫秒数，单次最多 10 秒 |

### 系统音量 / 媒体

| 函数 | 说明 |
|---|---|
| `ctx.volume_set(level)` | 设置主音量，`0..100`，越界自动截断 |
| `ctx.volume_change(delta)` | 相对增减，如 `-5` / `+5` |
| `ctx.volume_mute_toggle()` | 切换静音 |
| `ctx.media_play_pause()` | 播放/暂停 |
| `ctx.media_next()` | 下一首 |
| `ctx.media_prev()` | 上一首 |
| `ctx.media_stop()` | 停止 |

### 应用启动

| 函数 | 说明 |
|---|---|
| `ctx.launch_app(app)` | 启动应用，支持显示名、`.app` 文件名、bundle id 或完整路径 |

```rhai
// 以下写法都可用（前提是本机已安装）
ctx.launch_app("VidHub");                      // Info.plist 中的显示名
ctx.launch_app("MediaCenter");                 // .app 文件名
ctx.launch_app("/Applications/MediaCenter.app"); // 完整路径
ctx.launch_app("com.example.player");          // bundle id
```

例如应用文件名是 `MediaCenter.app`，但显示名是 `VidHub`，三种写法都能启动同一个应用。

### OBS（需在设置页启用 OBS 并填写地址/端口/密码）

| 函数 | 说明 |
|---|---|
| `ctx.obs_available()` | 返回 `bool`，是否已配置 OBS 客户端 |
| `ctx.obs_start_stream()` / `ctx.obs_stop_stream()` | 开始 / 停止推流 |
| `ctx.obs_start_record()` / `ctx.obs_stop_record()` | 开始 / 停止录像 |
| `ctx.obs_start_replay_buffer()` | 开启回放缓存 |
| `ctx.obs_stop_replay_buffer()` | 关闭回放缓存 |
| `ctx.obs_save_replay_buffer()` | 保存回放 |
| `ctx.obs_set_scene(scene)` | 切换当前节目场景 |
| `ctx.obs_trigger_transition()` | 触发工作室模式转场 |
| `ctx.obs_set_input_mute(input, muted)` | 设置输入静音，`muted` 为 `bool` |
| `ctx.obs_toggle_input_mute(input)` | 切换输入静音 |
| `ctx.obs_set_input_volume(input, db)` | 设置输入音量（分贝，支持整数或小数） |
| `ctx.obs_set_source_visible(scene, source, visible)` | 设置源显隐，`visible` 为 `bool` |
| `ctx.obs_toggle_source_visible(scene, source)` | 切换源显隐 |

OBS 未启用时调用 `obs_*` 会返回错误：`OBS 未启用：请在设置页开启 OBS 并填写地址/端口/密码`。

## 5. 脚本语言基础

Rhai 本身是完整脚本语言，**变量、`if`、`for`、`while`、数组、map、函数都不需要 `ctx` 前缀**；`ctx` 只用于调用宿主能力（音量、媒体、应用启动、OBS、sleep）。

### 变量与条件

```rhai
let volume = 30;
if volume < 20 {
    ctx.log("音量偏低");
} else if volume < 60 {
    ctx.log("音量适中");
} else {
    ctx.log("音量偏高");
}
```

### for / while 循环

```rhai
let scenes = ["开场", "游戏", "结束"];
for scene in scenes {
    ctx.obs_set_scene(scene);
    ctx.sleep(500);
}

for i in 0..3 {
    ctx.log("第 " + i + " 次");
}

let n = 0;
while n < 3 {
    n += 1;
    if n == 2 {
        continue;
    }
    ctx.log("n = " + n);
}
```

- `0..3` 是左闭右开区间，循环 3 次（0、1、2）。
- 支持 `break` 与 `continue`。
- 循环次数同样受「最大操作数 100,000」限制，避免死循环。

### 等待

```rhai
ctx.obs_start_record();
ctx.sleep(800); // 毫秒
ctx.obs_set_scene("游戏");
```

`ctx.sleep(ms)` 会暂停当前插件调用，单次最多 10 秒（超过按 10 秒处理）。sleep 不消耗沙箱操作数，但会占用本次调用的时间。

### 辅助函数

```rhai
fn switch_scene(ctx, name, delay) {
    ctx.obs_set_scene(name);
    ctx.sleep(delay);
}

fn on_press(ctx) {
    switch_scene(ctx, "开场", 600);
    switch_scene(ctx, "游戏", 600);
}
```

### 数组与 map

```rhai
let scenes = ["开场", "游戏"];
let config = #{ scene: "游戏", delay: 500 };

ctx.obs_set_scene(config.scene);
ctx.sleep(config.delay);
```

## 6. 安全与资源限制

脚本运行在沙箱中，内置以下上限，防止死循环或资源滥用：

| 限制 | 值 |
|---|---|
| 最大操作数 | 100,000 |
| 最大字符串长度 | 4096 |
| 最大数组长度 | 256 |
| 最大 map 数量 | 64 |
| 最大调用层级 | 16 |
| 单次 sleep 上限 | 10 秒 |

超过限制会中断执行并返回错误。脚本无法读写文件、发起网络请求或执行系统命令。

## 7. 完整示例

创建 `plugins/meeting.rhai`：

```rhai
// @id: meeting
// @name: 会议模式
// @version: 1.0.0
// @description: 静音麦克风、隐藏摄像头并切换到会议场景

fn meeting_mode(ctx) {
    // OBS 名称需与 OBS 中实际一致
    ctx.obs_set_scene("会议");
    ctx.obs_set_input_mute("麦克风/Aux", true);
    ctx.obs_set_source_visible("会议", "摄像头", false);
    ctx.log("已进入会议模式");
}

fn leave_meeting(ctx) {
    ctx.obs_set_input_mute("麦克风/Aux", false);
    ctx.obs_set_source_visible("会议", "摄像头", true);
    ctx.log("已退出会议模式");
}
```

重启 RustDeck 后可用 `GET /api/plugins` 看到 `meeting` 及两个入口。

## 8. 绑定到面板按钮

在设置页新增按钮，类型选「插件」，填写插件 ID 与入口；或直接写入 `config.toml`。插件按钮与普通按钮共用同一套按钮配置：

| 字段 | 必填 | 说明 |
|---|---|---|
| `id` | 是 | 按钮唯一标识，不能重复 |
| `label` | 是 | 按钮文字 |
| `icon` | 否 | 图标（emoji 或短文本），留空显示 `•` |
| `color` | 否 | 强调色 `#RRGGBB`，留空使用默认深色风格 |
| `size` | 否 | `small` / `medium` / `large`，默认 `medium` |
| `visible` | 否 | 是否在控制面板显示，默认 `true`；设为 `false` 只隐藏、不删除 |
| `action` | 是 | 插件动作：`{ type = "plugin", plugin_id = "...", entry = "..." }` |

示例：

```toml
[[buttons]]
id = "meeting_on"
label = "会议模式"
icon = "■"
color = "#f0a35e"
size = "large"
action = { type = "plugin", plugin_id = "meeting", entry = "meeting_mode" }
```

对应 JSON（`/api/config`）形式：

```json
{
  "id": "meeting_on",
  "label": "会议模式",
  "icon": "■",
  "color": "#f0a35e",
  "size": "large",
  "action": { "type": "plugin", "plugin_id": "meeting", "entry": "meeting_mode" }
}
```

### 按钮风格

- **颜色**：`color` 用作按钮描边、图标与背景微光；支持 `#RRGGBB`，留空恢复默认。设置页提供颜色选择器和「默认」按钮。
- **尺寸**：`size` 支持 `small`（紧凑）、`medium`（默认）、`large`（宽屏下占两列、图标更大），设置页可直接选择。
- **面板快捷编辑**：长按任意按钮进入编辑模式，可拖动排序、切换尺寸、修改名称/图标/颜色或删除；插件动作本身仍在设置页配置。
- **显示开关**：设置页每条按钮都有「显示」复选框；取消后按钮保留配置和动作，只是不再出现在控制面板。
- **状态反馈**：插件执行成功后按钮绿色高亮并提示「已生效」；OBS 插件入口还会常驻显示推流、录制、静音等状态。

控制面板点击按钮即调用对应入口；成功后按钮绿色高亮并提示「已生效：会议模式」。

## 9. 调试

列出插件及入口：

```bash
curl -s http://127.0.0.1:8765/api/plugins
```

手动执行入口：

```bash
curl -X POST http://127.0.0.1:8765/api/plugins/meeting/run \
  -H 'Content-Type: application/json' \
  -d '{"entry":"meeting_mode"}'
```

若设置了鉴权 token，追加请求头：`-H "Authorization: Bearer <token>"`。

成功返回 `204`；失败返回对应状态码与 `{"error": "..."}`。

## 10. 常见问题

- **改了脚本没生效**：插件仅在启动时加载，请重启 RustDeck。
- **`No source was found by the name of ...` / 场景不存在**：脚本里的场景名或输入源名与 OBS 实际名称不一致，请在 OBS 中核对后修改。
- **`OBS 未启用`**：到设置页启用 OBS 并填写正确的地址、端口、密码，或扫描 OBS 连接二维码。
- **入口执行报错**：确认函数签名是 `fn 名称(ctx)`、函数名与按钮里的 `entry` 完全一致。
