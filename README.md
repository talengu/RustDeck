# RustDeck

> 用一块网页，掌控你的整台电脑。

RustDeck 是一个用 **Rust 内核 + 原生 Web 前端** 打造的远程控制台。手机、平板、另一台电脑打开浏览器，就能控制 macOS、Windows 或 Linux 主机的音量和媒体、驱动 OBS 直播、模拟触控板与键盘、一键启动应用——无需安装任何客户端，也无需 Node 或额外运行时。

一个二进制，内嵌全部前端资源，启动即用。

<p align="center">
  <img src="docs/screenshots/panel.png" width="320" alt="RustDeck 控制面板">
  <img src="docs/screenshots/settings.png" width="520" alt="RustDeck 设置页">
</p>
<p align="center"><sub>控制面板 · 设置页：分组、折叠、显示开关与实时状态</sub></p>

## 下载

<p align="center">
  <a href="https://github.com/talengu/RustDeck/releases/latest">
    <img src="https://img.shields.io/badge/下载-RustDeck%20DMG-4f9cf9?style=for-the-badge&logo=apple&logoColor=white" alt="下载 RustDeck DMG">
  </a>
</p>

- [最新 Release](https://github.com/talengu/RustDeck/releases/latest)
- macOS 直接下载：[RustDeck.dmg](https://github.com/talengu/RustDeck/releases/latest/download/RustDeck.dmg)
- Windows 直接下载：[rustdeck.exe](https://github.com/talengu/RustDeck/releases/latest/download/rustdeck.exe)
- Linux 直接下载：[rustdeck](https://github.com/talengu/RustDeck/releases/latest/download/rustdeck)
- 如果直链暂不可用，请在 Release 页面选择对应文件。

> 新版 Release 会同时提供稳定文件名 `RustDeck.dmg` 与带版本号的 `RustDeck-x.y.z.dmg`；Windows exe 与 Linux 二进制由 CI 构建。

---

## 为什么是 RustDeck

- **真·系统级控制**：不是模拟界面，而是直接操控系统音量、媒体播放与鼠标键盘（macOS / Windows / Linux）。
- **零客户端**：任何有浏览器的设备都能用，局域网扫码即连。
- **单文件分发**：Rust 编译产物内嵌前端，拷走一个二进制就能跑。
- **可编程**：内置 Rhai 脚本插件，直播流程、快捷动作都能自定义。
- **为手机而生**：触控板、按钮、状态提示都针对触摸操作设计。

---

## 核心功能

### 系统音量与媒体，一屏掌控

- 音量卡片内置 **− / 滑块 / +** 与静音开关，一屏完成调节，实时同步到 macOS 系统。
- 播放 / 暂停 / 上一首 / 下一首 / 停止，直接驱动系统媒体会话。
- 音量与静音状态经 WebSocket 实时推送，多端保持同步。

### OBS 直播控制台

- 通过 obs-websocket v5 连接 OBS Studio。
- 推流、录像、回放缓存启停与保存，场景切换、工作室转场。
- 麦克风静音、输入音量、摄像头/源显隐，一键完成。
- **扫描二维码即可配网**：直接扫描 OBS「WebSocket 连接信息」二维码，自动填入地址、端口与密码。
- **按钮常驻状态**：实时显示「推流中 / 录制中 / 已静音 / 摄像头开 / 当前场景」，不是一闪而过的“已按下”。
- **能力开关联动**：关闭 OBS 控制后，面板上相关按钮自动隐藏，避免误触。

### 虚拟触控板与键盘

- 面板内置触控板：拖动移动鼠标，轻点即左键；另有右键、双击、滚轮上下。
- 触控板可在**设置页关闭**；关闭后面板隐藏该区域，鼠标控制接口也会拒绝请求。
- **一键启动应用**：从设置页检测到的已安装应用中选择，如 IINA、VidHub；也支持填写 `.app` 完整路径。
- **自定义按键按钮**：空格、方向键、Enter、Esc、F1–F12、字母，以及 `⌘⇧F`、`Ctrl+Alt+←` 等组合键。
  - 典型用法：启动播放器 → 空格暂停 → 左右方向键快退/快进。
- **远程文本输入**：先在 Mac 上点中输入框，再在网页输入并发送，文字直接注入到当前焦点控件——用手机也能“打字”到 Mac。可在设置页关闭，关闭后面板隐藏输入框，文本注入接口也会拒绝请求。

### 可编程的 Rhai 插件

- 用 Rhai 脚本扩展能力，无需重新编译 Rust。
- 支持变量、`if`/`else`、`for`/`while`、数组、map、辅助函数与 `ctx.sleep(ms)`，可编排多步流程。
- 沙箱运行，只暴露白名单能力（音量、媒体、应用启动、OBS），内置操作数与资源上限，防止死循环与滥用。
- 元数据声明（id / 名称 / 版本 / 描述），一个脚本可暴露多个入口，直接绑定到按钮。
- 开发规范、`ctx.*` 能力表、示例与调试方法见 [plugins/README.md](plugins/README.md)。
- 应用内置 Wiki 提供同一份插件文档与按钮功能说明：<http://127.0.0.1:8765/wiki>。

### 属于你的控制面板

- 按钮自由增删改，支持**拖动排序**、**自定义颜色风格**与**小 / 中 / 大三档尺寸**并自动保存。
- 设置页按动作自动分类（音量 / 媒体 / OBS / 应用等），每条按钮默认折叠，展开后编辑；可取消「显示」只隐藏、不删除。
- 设置页修改按钮、标题、触控板等会**自动保存并立即同步到面板**；「保存」按钮仍保留，Token 与 OBS 密码需手动提交。
- **像桌面小组件一样长按编辑**：长按进入编辑模式，拖动排序、调整大小、修改外观或删除，点「完成」退出。
- 按钮下方**常驻显示真实状态**，激活态高亮。
- 能力即入口：当前平台不支持的功能，对应按钮自动禁用或隐藏。
- 设置页可视化编辑：服务器、标题、按钮、OBS 连接一应俱全。
- 设置页提供**局域网二维码**，手机相机一扫即连。

### 菜单栏常驻

- macOS 菜单栏显示 **RustDeck ●/○**：● 表示 Web 服务运行中，○ 表示已停止。
- 一键**启动 / 关闭 Web 服务**，无需打开终端。
- 菜单中可直接打开控制面板、**设置页（含手机扫码二维码）**，或退出应用。

### 安全与实时

- 可选 **Bearer Token 鉴权**，REST 与 WebSocket 全链路校验。
- WebSocket 实时推送状态变更与配置更新，多端一致。
- 默认监听局域网，适合家用与内网直播场景。

---

## 快速开始

```bash
# 构建并运行（macOS，默认使用原生后端）
cargo run --release
```

打开 <http://127.0.0.1:8765>；同一局域网内的手机访问 `http://<你的局域网 IP>:8765`。

macOS 下启动后，菜单栏会出现 **RustDeck** 图标：● 运行中、○ 已停止，点击即可启停 Web 服务。

- 设置页：<http://127.0.0.1:8765/settings>
- 内置 Wiki：<http://127.0.0.1:8765/wiki>（插件开发 / 按钮功能）
- 想在其它平台体验界面，可用模拟后端：`RUSTDECK_BACKEND=mock cargo run`
- 配置文件：命令行运行时在可执行文件同目录；打包为 `.app` 后位于 `~/Library/Application Support/RustDeck/`。均可在设置页修改。

### Windows

Windows 10/11 原生后端支持：

- 主音量与静音（需要系统存在默认音频输出设备）
- 系统媒体键：播放/暂停、上一首、下一首、停止
- 鼠标移动/点击/滚轮、键盘组合键、远程文本输入
- 通过 ShellExecute 启动应用，并自动发现开始菜单应用

```powershell
cargo build --release
.\target\release\rustdeck.exe
```

打开 <http://127.0.0.1:8765>。配置文件 `config.toml` 位于 exe 同目录。

也可以在 macOS / Linux 交叉编译（需要 `mingw-w64`）：

```bash
cargo build --release --target x86_64-pc-windows-gnu
```

当前 Windows 暂不支持应用级音量、当前播放信息与菜单栏/托盘；没有默认音频设备时，音量接口会返回明确的错误。GitHub Actions 会自动构建 `rustdeck.exe`。

> Windows 版本暂未代码签名，首次运行如遇 SmartScreen，请选择「更多信息 → 仍要运行」。

### Linux（Debian / Ubuntu 等）

Linux 原生后端通过系统自带命令行工具工作，先按需安装：

```bash
# 音量（PipeWire 用户装 pipewire-bin 即可提供 pactl；纯 WirePlumber 也可用 wpctl）
sudo apt install pulseaudio-utils
# 媒体控制与当前播放信息
sudo apt install playerctl
# X11 会话的鼠标/键盘注入
sudo apt install xdotool
# Wayland 会话的输入注入（需要 /dev/uinput 权限）
sudo apt install ydotool
```

然后构建并运行：

```bash
cargo build --release
./target/release/rustdeck
```

打开 <http://127.0.0.1:8765>。

- 能力按环境自动检测：缺少 `pactl`/`wpctl` 时音量按钮禁用，缺少 `playerctl` 时回退发送 XF86 媒体键，缺少 `xdotool`/`ydotool` 时触控板与键盘按钮禁用。
- 应用列表来自 `.desktop` 桌面入口（含 Flatpak / Snap），启动优先走 `gio launch`。
- 配置文件默认在可执行文件同目录；该目录不可写时使用 `~/.config/rustdeck/config.toml`。
- Wayland 下的滚轮暂不支持；远程文本输入依赖 `xdotool`（X11）或 `ydotool`。
- 暂不支持应用级音量与托盘图标。

### 连接 OBS

1. OBS → 工具 → WebSocket 服务器设置 → 启用服务器，记下端口与密码。
2. RustDeck 设置页「OBS 连接」中填写，或直接**扫描 OBS 的二维码**自动填入。
3. 在「按钮」中新增类型为「插件」、插件 ID 为 `obs`、入口如 `start_stream` / `toggle_mic` 的按钮。

### 鼠标 / 键盘控制需要授权

虚拟触控板、按键与远程文本输入使用 macOS 的 CGEvent 注入，需要在
**系统设置 → 隐私与安全性 → 辅助功能** 中勾选 `RustDeck`（命令行运行时显示为 `rustdeck`）。

```bash
open "x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility"
```

> 首次使用触控板/按键时，系统会弹出授权请求，并把应用加入列表。
> 若列表里没有：点 `+` 选择 `RustDeck.app`（命令行运行时按 `Cmd+Shift+G` 输入二进制路径）；
> 从终端启动时，也可能需要给终端应用授权。启动应用不需要此权限。

---

## 上传到 GitHub

首次上传：

```bash
git init
git add .
git commit -m "Initial commit"
git branch -M main
git remote add origin git@github.com:<你的账号>/RustDeck.git
git push -u origin main
```

`target/`、`dist/`、`config.toml`、个人 `plugins/*.rhai`、`.screenshots/` 等会被忽略；
内置的 `plugins/obs.rhai` 会保留。若不想公开 `架构.md` 或 `开发计划书.md`，可将它们加入 `.gitignore`。

## GitHub Actions 自动构建

工作流位于 [`.github/workflows/build-dmg.yml`](.github/workflows/build-dmg.yml)、
[`build-windows.yml`](.github/workflows/build-windows.yml) 与
[`build-linux.yml`](.github/workflows/build-linux.yml)。

- **push 到 `main`**：运行测试并构建 DMG，可在 Actions 运行记录中下载 `RustDeck-dmg` 产物。
- **Windows / Linux 工作流**：同样在 push 与 tag 时构建 `rustdeck.exe` 与 `rustdeck` 二进制。
- **推送 `v*` 标签**：自动创建 GitHub Release，附上带版本号的 DMG 和稳定文件名 `RustDeck.dmg`。
- **手动运行**：Actions →「构建 macOS DMG」→ Run workflow。
- CI 使用 `macos-latest`（Apple Silicon），产物为 arm64 DMG。
- 工作流会校验标签版本与 `Cargo.toml` 的 `version` 是否一致。

发版步骤：

```bash
# 1. 修改 Cargo.toml 中的 version
# 2. 提交后打标签并推送
git tag v0.1.0
git push origin v0.1.0
```

CI 环境没有本地自签名证书，`package_macos.sh` 会自动回退到 ad-hoc 签名。
首次打开 DMG 中的应用需右键 →「打开」；ad-hoc 签名在每次更新后可能需要重新授予辅助功能权限。
如需固定签名，可在工作流中导入证书并设置 `RUSTDECK_SIGN_KEYCHAIN`、`RUSTDECK_SIGN_IDENTITY`、`RUSTDECK_SIGN_KEYCHAIN_PASS`。

---

## 功能一览

| 模块 | 能力 |
| --- | --- |
| 音量 | 主音量调节、静音切换、实时同步 |
| 媒体 | 播放/暂停、上/下一首、停止 |
| OBS | 推流、录像、回放、场景、转场、麦克风、源显隐 |
| OBS 配置 | 二维码扫描、连接测试、状态轮询 |
| 触控板 | 移动、左键、右键、双击、滚轮 |
| 键盘 | 启动应用、自定义按键与组合键、远程文本输入 |
| 插件 | Rhai 脚本、沙箱、多入口、按钮绑定 |
| 面板 | 自定义按钮、颜色风格、三档尺寸、长按编辑、拖动排序、状态常驻、能力联动 |
| 文档 | 内置 Wiki：插件开发与按钮功能（`/wiki`） |
| 菜单栏（macOS） | 运行状态、启动/关闭 Web、打开面板、退出 |
| 平台 | macOS 完整支持；Windows 支持音量、媒体键、鼠标/键盘/文本、启动应用；Linux 支持音量、媒体（含播放信息）、输入与应用启动；其它平台回退 mock |
| 安全 | 可选 Token 鉴权、WebSocket 鉴权 |

> Windows 版暂不含应用级音量、当前播放信息与菜单栏/托盘；音量需要系统存在默认音频输出设备。
> Linux 版暂不含应用级音量与托盘；Wayland 会话的滚轮暂不支持。

---

## 性能与资源占用

以下为本机实测数据（macOS 26.2.1，Apple Silicon，release 构建 0.1.0，ad-hoc 签名）。
测试对象为打包后的 `RustDeck.app`（含菜单栏）。

| 指标 | 空闲 | 负载（20000 次 `/api/status`，并发 24） |
| --- | --- | --- |
| 物理占用 footprint（菜单栏模式） | 16.3 MB | 峰值 16.4 MB |
| 物理占用 footprint（headless） | 3.3 MB | — |
| 常驻内存 RSS（含共享框架页） | 73 – 79 MB | 峰值约 80 MB |
| CPU 占用（含 1 个面板） | 1.5% | 59.1%（单核口径，约 0.59 核） |
| 吞吐 | — | 约 6530 请求/秒 |
| 线程数 | 13 – 15 | 15 |

- RSS 中包含 AppKit / Foundation 等**共享框架页**；`vmmap -summary` 实测物理占用（footprint）
  菜单栏模式 16.3 MB，无菜单栏 headless 模式仅 3.3 MB，差值主要来自 AppKit 共享框架。
- 空闲 CPU 与面板连接相关：无客户端时实测 **0.00%**；打开控制面板时约 **1.5%**，
  主要来自每秒一次的系统音量/媒体状态读取（`AudioObjectGetPropertyData`）。
- 菜单栏采用**事件驱动刷新**：仅在启动与切换 Web 服务后按需刷新，不再每秒轮询 UI。
- 连续压测后 footprint 约 16.4 MB，未观察到内存增长。
- 应用体积：`.app` 4.9 MB，单文件二进制 4.4 MB，DMG 2.8 MB。
- 可用 `RUSTDECK_NO_MENUBAR=1` 以纯 Web 服务方式运行（headless）。
- `ps` 中的虚拟内存（VSZ）为数百 GB，属于地址空间预留，不代表实际物理占用。

> 测试方法：`ps -o rss/cputime` 采样 + 并发 HTTP 请求。数值随硬件、macOS 版本、
> 面板连接数以及是否启用 OBS 轮询而变化。

---

## 项目结构

```
src/
  main.rs            启动、配置加载、服务装配
  config.rs          TOML 配置与按钮动作模型
  state.rs           共享应用状态
  events.rs          实时事件与状态快照
  platform/          平台抽象：mock / macOS / Windows / Linux 原生实现
  web/               Axum 路由、REST API、鉴权、WebSocket
  plugin.rs          Rhai 插件引擎与沙箱
  obs.rs             OBS WebSocket 客户端、二维码解析
web/                 原生 HTML/CSS/JS 前端（编译期内嵌）
plugins/             Rhai 插件脚本与开发文档
scripts/             macOS 打包与 DMG 脚本
assets/              应用图标与安装说明
.github/workflows/   GitHub Actions：自动测试、构建 DMG、Windows exe 与 Linux 二进制
```

## 路线图

- [x] 音量、媒体、状态推送
- [x] Rhai 插件与 OBS 集成
- [x] 扫码配置、按钮状态与拖动排序
- [x] 虚拟触控板、按键与应用启动、远程文本输入
- [x] Windows 原生后端：音量、媒体键、输入、启动应用
- [x] Linux 原生后端：PulseAudio/PipeWire 音量、playerctl 媒体、X11/Wayland 输入、桌面入口启动
- [ ] Windows 托盘、应用级音量与当前播放信息
- [ ] Linux 托盘、应用级音量与 Wayland 滚轮
- [ ] 更多设备与自动化场景

---

**RustDeck** —— 把整台电脑，装进一块网页里。
