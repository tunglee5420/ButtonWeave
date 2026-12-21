# Logi Mouse · Rust / egui 重写版

面向 **MX Master 3S / MX Master 3S Lite** 的本地 Logi Options+ 替代品。界面使用 **egui / eframe** 原生绘制，HID++ 2.0 通信、快捷键动作、持久化配置都在 Rust 进程中完成，不使用 Electron / WebView，无遥测、无账号、无云同步。

![Logi Mouse 按键配置页示意](docs/screenshot-main-current.webp)

以下截图由当前界面的验收窗口生成，鼠标和电量使用演示数据。实体设备状态会根据实际连接和权限显示。

## 当前状态

- 版本：`0.1.0`，本地测试构建可从 `dist/Logi Mouse.app` 安装；菜单栏后台、登录启动、单击/双击动作和映射配置已通过自动化测试与原生窗口流程检查
- 适用：macOS 12+（在本机 macOS 27 / Apple Silicon 上开发并验证），Logitech MX Master 3S 系列
- 下载/分发：本地 ad-hoc 签名 `.app`，DMG 位于 `dist/Logi Mouse - Tray.dmg`（未公证，供本机安装测试）
- 大小：发布二进制约 3.6 MB；纯 Rust + native egui，无常驻浏览器内核

## 已实现功能

### 真实设备读取（HID++ 2.0 over Bluetooth LE）

- 通过 **IOHIDManager** 以 VendorID/ProductID（`0x046D` / `0xB034`）共享匹配 MX Master 3S，在同一 HID++ 报告流中收发厂商报告（Report ID `0x11`），在 BLE 直连索引 `0xFF` 上通讯
- 读取鼠标名称、固件版本、电量与充电状态（Unified Battery / Battery Status / Battery Voltage 回退）
- 动态发现 HID++ 功能表，通过 `REPROG_CONTROLS_V4 (0x1B04)` 读取固件实际暴露的按键、能力位、分组、拦截状态与重映射状态
- 读取并控制 `THUMB_WHEEL (0x2150)` 横向拇指滚轮与 `SMART_SHIFT (0x2110)` 主滚轮阻尼
- 不硬编码按键列表；“设备状态”页展示原始 CID、能力标签和当前映射

本机 MX Master 3S 实际读到的内容（2026-12-20）：

| CID | 名称 | 能力标记 | 可自定义 |
| --- | --- | --- | --- |
| `0x0050` | 左键 | `0x0401`（MSE + 分析事件） | 否，系统保留 |
| `0x0051` | 右键 | `0x0401` | 否，系统保留 |
| `0x0052` | 中键 | `0x0531`（MSE / 可重映射 / 可拦截 / 分析事件） | 是 |
| `0x0056` | 前进侧键（拇指上方、靠前） | `0x0531` | 是 |
| `0x0053` | 后退侧键（拇指下方、靠后） | `0x0531` | 是 |
| `0x00C3` | 手势按钮（拇指托下方） | `0x0531` | 是 |
| `0x00C4` | 主滚轮阻尼切换键（SmartShift，主滚轮后方） | `0x0531` | 是 |
| `0x00D7` | 虚拟控制 | `0x03A0`（虚拟 / 可拦截等） | 否，只读展示 |

另有两个不属于 `REPROG_CONTROLS_V4` 的滚轮能力：

| HID++ 特性 | 界面呈现 | 说明 |
| --- | --- | --- |
| `THUMB_WHEEL 0x2150`（功能索引 `0x10`） | **#8 拇指滚轮 · 上滚**、**#9 拇指滚轮 · 下滚** | 侧面拇指滚轮的上下两个方向，可分别映射动作；未映射时保持原生横向滚动 |
| `SMART_SHIFT 0x2110`（功能索引 `0x0E`） | **#7 主滚轮阻尼切换键** 的动作选项“主滚轮阻尼” | **中间 MagSpeed 主滚轮**在棘轮（有阻尼）与自由滚动（无阻尼）之间切换；横向拇指滚轮本身没有阻尼结构 |

电量经 Unified Battery 读出为 100%，固件显示 `BL1 105.02.0009 / RBM 34.02.0009`，共发现 37 个 HID++ 功能。

### 按键自定义

在“按键配置”中选择鼠标示意图编号或右侧列表项。中键、侧键、手势键和阻尼键可分别为**单击**和**双击**设置动作，两个动作需各自点击应用。两次按下之间必须松开，间隔小于 300 毫秒时只触发双击。未配置双击时单击立即生效，配置双击后单击会等待 300 毫秒。只配置双击时单击无操作。左、右键保留系统功能，拇指滚轮按方向配置。

1. **快捷键**：点击录制框后按下组合键；内置常用预设（复制、粘贴、区域截图、聚焦搜索、切换应用、全部窗口）。界面与后端共用一组 `KeyboardEvent.code` 风格的键名，后端映射到 macOS 虚拟键码，并校验、去重修饰键。
2. **打开应用**：填写 macOS 应用名（如 `Safari`、`Calculator`）后通过 `/usr/bin/open -a` 启动；提供快捷选项。
3. **打开网址**：仅接受 `https://`、`http://`、`mailto:`，通过 `/usr/bin/open` 打开。
4. **主滚轮阻尼**：切换中间主滚轮的棘轮阻尼/自由滚动模式（`SMART_SHIFT`），详见下一节。
5. **左右滚动**：向指定方向滚动页面或列表。拇指滚轮方向映射后按每次拨动的 HID++ delta 连续合成横向滚动（速度跟随拨动）；普通按键每按一次滚动固定距离。
6. **双击左键** 在指针位置模拟两次左键点击。可将侧键的单击配置为此动作。
7. **无操作**：拦截该按键并忽略，不传递给系统。
8. **清除映射** 可单独清除单击或双击，清除该键的最后一项映射后恢复固件默认功能。

**横向拇指滚轮方向**（#8/#9）的编辑页把「左右滚动」放在首位并预选：未映射时拨动方向分别对应自然滚动方向，映射后同样可以改为其他任意动作；其他按键也都可以选择左右滚动。主列表已隐藏固件只读虚拟控制 `0x00D7`，按钮配置页干净地对应 1–9。

应用流程：

- `setCidReporting (0x30)` 把按键临时 DIVERT 到当前应用（`bfield = 0x03`，`Xvalid` 位同时置位），并在写入后用 `getCidReporting (0x20)` 回读确认 `DIVERTED` 位
- 原子写入 `~/Library/Application Support/LogiMouseRust/config.json`；启动时自动重新应用保存的映射
- 收到 `REPROG_CONTROLS_V4` 按键通知（最多 4 个 big-endian CID，松开时全 0），按“按下沿”触发动作，避免重复触发
- 键盘动作使用 `CGEventSourceCreate` + `CGEventCreateKeyboardEvent` + `CGEventSetFlags` 发送，修饰键会先按下、后释放，以兼容依赖物理修饰键状态的应用
- 关闭窗口后，Logi Mouse 继续在菜单栏运行，保留鼠标映射。点击菜单栏图标可显示主窗口、切换登录时启动或退出应用。退出时解除临时拦截并保留配置，下次启动自动恢复映射
- 当本应用已保存映射时，启动连接会清理其他 HID++ 客户端留下的临时拦截（只处理未持久化拦截、且不在本应用配置中的按键），避免出现“侧键没反应”的僵尸状态；**配置为空时不会修改任何设备的拦截状态**

### 横向拇指滚轮与主滚轮阻尼（本次补齐）

#### 拇指滚轮 `THUMB_WHEEL (0x2150)`

- `getMode (0x10)` 返回 `[diverted, inverted, ...]`；`setMode (0x20)` 写入 `[diverted, inverted]` 后立即回读确认。应用会保留设备原有的 invert 位。
- **没有配置拇指滚轮动作时**：连接后若发现该轴被其他程序置为 diverted，会写入 `diverted = 0`，把拇指滚轮交还给原生横向滚动（实测设备回读 `[0, 0]`）。
- **配置了任一方向动作时**：连接或首次应用动作时写入 `diverted = 1`（实测配置 `ff01` 后回读 `[1, 0]`），由动作线程接收 `0x2150` 的 HID++ 通知。
- 通知格式（本机真实抓包 455 条事件）：`[0x11, dev, feat_idx, 0x00, delta_hi, delta_lo, period, position, seq, ...]`。`delta` 是有符号 16 位大端数：**负值 = 上滚，正值 = 下滚**。
- 一次拨动会产生一串 ±1–3 的小事件。动作按“手势”去重：方向变化、或停顿 ≥220 ms 后重新拨动时触发一次；同一方向连续拨动不会连续轰炸快捷键。
- 若只映射了一个方向：该方向触发自定义动作；另一个未映射方向由 `CGEventCreateScrollWheelEvent` 合成横向滚动事件，保持侧滚仍可用。
- 退出应用时，若拇指滚轮由本应用接管，会写回 `diverted = 0`；单方向“恢复默认”若另一方向仍映射则继续保留接管；全部恢复默认时再次交还原生滚动。

#### 主滚轮阻尼 `SMART_SHIFT (0x2110)`

- `getSmartShift (0x00)` 返回 `[mode, threshold, ...]`；`setSmartShift (0x10)` 写入 `[mode, threshold]`。本机读取为 `[2, 12, 10...]`（mode 2 = 棘轮有阻尼；mode 1 = 自由滚动无阻尼；mode 0 = 速度感应 SmartShift）。
- **这里的阻尼只属于中间主滚轮（MagSpeed），不是说横向拇指滚轮有阻尼。** 新增动作 **`ToggleSmartShift`（界面名“主滚轮阻尼”）**：读取当前模式，在棘轮（2）与自由滚动（1）之间切换并回读确认。它可直接分配给 **#7 主滚轮阻尼切换键**（用于替代固件原生切换，方便统一管理），也可分配给其他按键或横向拇指滚轮方向作为触发源。
- “测试”按钮对主滚轮阻尼动作走引擎方法，可直接切换设备；其他动作仍走原有 `CGEvent`/`open` 路径。

### 界面

- 深色设备中心布局：侧边栏 + 设备卡片 + 电量 + 大幅鼠标俯视矢量图 + 右侧按键/滚轮列表 + 下方全宽动作编辑器；去掉了旧版首页大号营销标题和分散的统计块，减少文字层级与杂乱感
- **重新绘制鼠标图示**：右手机身、左键/右键分缝、MagSpeed 主滚轮、主滚轮后方阻尼键、左翼前进/后退侧键、**新增可见的滚花拇指滚轮**、拇指托手势键与底部 MX 标识，热点编号与列表 #1–#9 一一对应（#4 前进在上、#5 后退在下；#8/#9 为拇指滚轮上下）
- **字体统一**：优先用 `Hiragino Sans GB`（同时覆盖简体中文与拉丁字母/数字）渲染正文和粗体，`Arial` 仅作后备，`Apple Symbols` 提供 `⌘⌥⌃⇧` 等符号；避免此前 Arial 数字/英文与 Hiragino 汉字混排导致的光心、行高不齐
- 中文界面，全部文案在 egui 中以 Rust 绘制
- 三个页面：**按键配置**、**设备状态**、**设置与权限**
- 引导弹窗：输入监控 → 蓝牙连接 → 辅助功能（三步）
- 权限状态实时刷新、离线提示条、运行日志、配置文件路径显示、复制日志
- “登录时自动启动”开关会让应用在登录后以 `--background` 模式进入菜单栏（写入/删除 `~/Library/LaunchAgents/com.litao.logimouse.plist`，下次登录生效）
- 界面示意图使用验收窗口的模拟设备数据：按键列表见 `docs/screenshot-main-current.webp`，双击动作编辑见 `docs/screenshot-edit.webp`，设置页见 `docs/screenshot-settings.webp`

![双击动作编辑示意](docs/screenshot-edit.webp)

![设置与权限页面示意](docs/screenshot-settings.webp)

### 权限说明

Logi Mouse 只需要两项 macOS 权限：

1. **输入监控**（Input Monitoring）：打开鼠标厂商 HID++ 接口、读取电量、拦截按键。应用不会记录键盘输入。
2. **辅助功能**：通过 `CGEvent` 合成快捷键。在本机 macOS 27 中文界面中，此页标题显示为 **“设备控制和数据访问”**（位于 系统设置 → 隐私与安全性 → 设备控制和数据访问，页面说明为“具有此许可的 App 可…监控键盘…控制 Mac 上的任何 App 等”）。不开启辅助功能时，仍可打开应用/网址或映射为无操作，但快捷键类动作会返回明确提示而非静默失败。

本机安装时的操作要点：

- 如果列表里没有 Logi Mouse：点列表左下的 **「+」** → 左侧点 **「应用程序」** → 右上搜索 `Logi Mouse`（等待几秒）→ 选中 `Logi Mouse.app` → **「打开」** → 打开开关
- 如果权限已经显示开启但应用仍提示“待开启”：通常是重新编译后 ad-hoc 签名（cdhash）变化，系统里保留的是旧条目的授权。在对应页面选中旧的 **Logi Mouse.app** → 点 **「−」** 移除 → 再用 **「+」** 重新添加当前 `/Applications/Logi Mouse.app` → 打开开关 → 重启应用
- 必要时可只重置本应用的辅助功能记录后再在界面里重新请求授权：
  `tccutil reset Accessibility com.litao.logimouse`（不要重置其他应用）

> ⚠️ 本应用是本地 ad-hoc 签名。每次重新运行 `scripts/build-app.sh` 后二进制 cdhash 会变化，可能需要在系统设置里刷新这两项授权；当前已安装且验证过的构建请勿随意替换。
>
> 2026-12-21 早晨最终重建后，已用 `tccutil reset ListenEvent com.litao.logimouse`、`tccutil reset Accessibility com.litao.logimouse` 清掉旧 cdhash 条目，并由用户在“输入监控”和“设备控制和数据访问（辅助功能）”里重新添加、打开了 `/Applications/Logi Mouse.app` 的两项开关；最终安装版启动后两项均显示“已授权”，设备连接与映射恢复正常。

## 与官方 Logi Options+ 共存

**不要同时运行 Logi Mouse 与官方 Logi Options+ 后台代理。** 本机实测，Logitech 的 HID++ 厂商接口只允许一个进程打开；两边同时运行会争用同一组可拦截按键，导致侧键/手势键表现异常或看似失效。

我验证时做了以下处理（没有卸载或修改官方应用的安装文件）：

- 已安装的官方 `/Applications/logioptionsplus.app` 与 `/Library/Application Support/Logitech.localized/LogiOptionsPlus/` 保持原样
- 测试期间曾临时停止官方后台代理 `com.logi.cp-dev-mgr`；系统后来重新拉起了它（当前可能有 `logioptionsplus_agent` 在运行，但 Logi Mouse 正在运行时它无法打开 HID++ 厂商接口）
- 正常使用本替代品前，请退出官方应用，并在不需要时停用其后台代理。可由用户自行执行（恢复只需重新加载或重新登录/重启）：

  ```bash
  # 临时停止官方后台代理（可逆；不卸载）
  launchctl bootout "gui/$(id -u)/com.logi.cp-dev-mgr" || true

  # 如需恢复官方代理
  launchctl bootstrap "gui/$(id -u)" /Library/LaunchAgents/com.logi.optionsplus.plist
  ```

  如果系统中还有 `com.logi.optionsplus.updater` 之类的守护进程会重新拉起代理，彻底停用需在官方应用设置里关闭其登录启动，或由用户决定是否卸载官方套件。**是否卸载官方 Options+ 由你决定，本次未执行卸载。**

## 使用

1. 确认 `/Applications/Logi Mouse.app` 已存在（本次已安装），双击打开；或从项目重新构建后运行 `open "dist/Logi Mouse.app"`。
2. 确认蓝牙已连接 MX Master 3S，鼠标已唤醒。应用应显示“已连接 · 蓝牙”和电量（本机为 100%）。
3. 在引导/设置页确认 **输入监控** 与 **辅助功能** 都是“已授权”。
4. 在“按键配置”页点选按键（圆点或列表行），选择动作 → 录制/填写 → **应用映射**。
5. 单击与双击分别应用。双击要求两次按下之间松开，并在 300 毫秒内完成第二次按下。设置双击后，单击动作会等待 300 毫秒；未设置双击时，单击立即执行。双击左键动作在当前指针位置点击两次。
6. 关闭主窗口会让应用缩到菜单栏并继续运行。点菜单栏图标可显示窗口；菜单里的“登录时启动”控制下次登录自动后台启动，“退出 Logi Mouse”会归还按键拦截。
7. 若应用意外退出后某个按键失灵，重新打开应用并恢复默认，或让鼠标休眠/重新连接以清理临时拦截。

映射保存在当前 macOS 用户的配置文件中。启动 Logi Mouse 后会自动恢复已保存的按键动作。横向拇指滚轮未设置动作时保留原生横向滚动；可在界面中选择 **#8 拇指滚轮 · 上滚** 或 **#9 拇指滚轮 · 下滚** 并应用动作。退出 Logi Mouse 后，设备按键恢复默认功能。

## 配置文件

`~/Library/Application Support/LogiMouseRust/config.json`

```json
{
  "version": 1,
  "mappings": {
    "0053": {
      "action": {
        "type": "keystroke",
        "code": "ArrowLeft",
        "modifiers": ["ctrl", "meta"],
        "label": "⌃⌘←"
      },
      "original_mapping_flags": 256,
      "original_mapped_to": 83
    },
    "ff01": {
      "action": {
        "type": "keystroke",
        "code": "KeyA",
        "modifiers": ["meta"],
        "label": "⌘A"
      }
    }
  },
  "launch_at_login": false
}
```

- 键为 4 位十六进制 CID（无 `0x` 前缀）；`ff01` / `ff02` 是应用内部为拇指滚轮上滚/下滚保留的合成键，不写入鼠标固件
- `action` 保存单击动作。可选字段 `double_action` 保存双击动作，`double_only` 为真时仅启用双击。旧配置无需转换。
- `original_mapping_flags` 保存映射前的非临时标志（即清掉 `DIVERTED` 位）；`original_mapped_to` 用于恢复原重映射目标
- 拇指滚轮映射不需要 `original_*` 字段；`diverted/inverted` 状态由 `THUMB_WHEEL` 模式实时管理，不写入配置
- 写入采用临时文件 + `rename` 的原子替换；映射生效前会先验证设备确认
- 不保存任何账号、遥测或鼠标按键历史

## 项目结构

```text
logi-mouse-rs/
├── Cargo.toml / Cargo.lock
├── src/
│   ├── main.rs          eframe 启动入口、窗口配置
│   ├── app.rs           全部 egui 界面与交互（约 3700 行；新版设备中心布局 + 矢量鼠标图示）
│   ├── theme.rs         颜色、字体、矢量图标、卡片样式
│   ├── backend.rs       UI ↔ 引擎后台线程、命令与消息
│   ├── engine.rs        HID++ 引擎、映射/恢复、按键事件工作线程、配置持久化
│   ├── iohid.rs         IOHIDManager 共享访问、HID++ 请求/通知多路复用（不独占/不冻结系统光标）
│   ├── hidpp.rs         HID++ 2.0 协议：功能发现、设备信息/电量、按键/拦截、THUMB_WHEEL、SMART_SHIFT
│   ├── actions.rs       macOS 虚拟键码、CGEvent 快捷键/横向滚动注入、打开应用/网址、动作校验
│   ├── permissions.rs   IOHIDCheckAccess/IOHIDRequestAccess、AXIsProcessTrusted、打开隐私页面
│   └── model.rs         前后端共享数据模型（serde）
├── packaging/Info.plist
├── icons/               icon.svg / icon.png / icon.icns
├── scripts/build-app.sh 编译 release + 打包 .app + ad-hoc codesign
├── src/bin/devicecheck.rs  只读状态/恢复诊断工具（开发用；打印 TW 模式、SmartShift、按键 DIVERTED 状态）
├── tools/probe.rs       只读 HID++ 设备诊断探针（开发用，不参与发布构建）
├── docs/screenshot-main-current.webp
├── docs/screenshot-edit.webp
├── docs/screenshot-settings.webp
└── README.md
```

实现不依赖 Tauri / WebView；此前的 Tauri 原型文件已移除。`Cargo.toml` 的 release profile 使用 `lto`、`opt-level="s"`、`strip`，同时设置 `panic="abort"`。依赖仅包括 `eframe/egui`、`serde/serde_json`、`chrono`（HID 访问通过系统 IOKit / CoreFoundation 框架的极简 FFI 完成，不再依赖 hidapi）。

## 构建

要求：macOS、Xcode Command Line Tools（`clang`、`codesign`、`sips`）、Rust（本机使用 Homebrew Rust 1.100.1，路径 `/opt/homebrew/bin`）、首次构建时可访问 crates 源。

```bash
export PATH="/opt/homebrew/bin:$PATH"
cd logi-mouse-rs
cargo test --bin logi-mouse
scripts/build-app.sh            # -> dist/Logi Mouse.app（自动 ad-hoc codesign）
ditto "dist/Logi Mouse.app" "/Applications/Logi Mouse.app"
```

注意：从源码重新构建会改变 cdhash，macOS 的输入监控/辅助功能授权需要按上文方式刷新。`cargo run --bin devicecheck -- status` 可只读查看当前 HID++ 状态；`-- clean` 会在测试后释放未持久化的临时拦截并把拇指滚轮恢复为原生滚动。

## 验证记录

在 2026-12-20 的本机 macOS 27.2.1（Apple Silicon）/ MX Master 3S（BLE，VID `0x046D`，PID `0xB034`，固件 `RBM22.02_0009`）上：

- [x] HID++ 2.0 连接成功（设备索引 `0xFF`），发现 37 个功能
- [x] 读取到设备名、固件、电量（100%）与充电状态
- [x] 枚举 8 个 `REPROG_CONTROLS_V4` 控制项，能力位、CID、Task ID 正确解析（修正过 `getCidReporting` 返回布局中 flags 字节偏移的问题）
- [x] `setCidReporting` 写入映射后设备回显、回读 `DIVERTED` 位为 1；映射写入 JSON
- [x] 正常退出后设备回读 `DIVERTED` 位为 0，映射配置保留
- [x] 重新启动后自动重新应用映射，原生按键在应用退出后恢复，重启后重新接管
- [x] 存在本应用映射时，启动清理其他客户端遗留的临时拦截
- [x] **实体按键端到端**：把后退侧键临时映射为普通字母 `A`，在应用自身输入框中聚焦后，按下鼠标实体后退侧键 → HID++ 通知 → 工作线程 → CGEvent → 输入框由 `xyz` 变为 `xyza`（用户现场确认并看到结果）
- [x] **修饰键组合**：映射为 `⌘⇧4` 后点击“测试”，系统 `screencaptureui`（`screencapture -pdin -z keyboard.selection`）被拉起，证实修饰键 + 数字键组合注入有效；测试覆盖层已关闭，未保存截图文件
- [x] **打开应用**：草稿输入 `Calculator` 后点击“测试”，系统计算器被启动，测试后已关闭
- [x] 权限不足时，快捷键动作返回明确错误提示；补齐输入监控与辅助功能（本机显示为“设备控制和数据访问”）后端到端通过
- [x] 自动化测试 16 项通过，覆盖快捷键事件、双击动作、300 毫秒双击识别、按键独立计时、配置兼容、通知解析与界面尺寸
- [x] 最终安装版重启验证：两项权限均显示“已授权”，设备已连接，原有映射自动恢复
- [x] **光标冻结问题修复**：初版通过 hidapi（IOHIDDeviceCreate + IOHIDDeviceOpen）打开复合 HID 设备，会导致系统收不到标准指针报告、打开应用时光标冻结。已改为 IOHIDManager + VID/PID 共享匹配；先以只读原型运行 25 秒并由用户在测试期间确认光标正常移动，随后修复版安装启动后再次由用户确认：打开 Logi Mouse 时移动光标、左右键与后退侧键均正常
- [x] 修复版重新获得授权并正常连接（用户重新添加 `/Applications/Logi Mouse.app` 到“输入监控”与“设备控制和数据访问/辅助功能”后，两项均显示已授权）
- [ ] 修复版上的真机按键映射端到端（实体侧键 → 动作）尚未再次复测；此前的端到端测试记录针对初版 hidapi 传输。修复版已通过 HID++ 功能发现、控制项读取、设备连接与光标共存验证
- [x] **拇指滚轮真机数据采集**：临时开启 `THUMB_WHEEL` diversion 后，用户滚动侧面滚轮，捕获 455 条真实 HID++ 通知；确认负 delta（如 `fffe = -2`）= 上滚、正 delta（如 `0002 = +2`）= 下滚，且连续拨动表现为一串 ±1–3 的 delta，序列字节在 0/1/2/3 之间变化
- [x] **拇指滚轮模式与映射接线验证**：无拇指映射时，新版连接后设备回读 `[0,0]`（原生滚动）；临时向配置加入 `ff01` 后启动新版，设备回读 `[1,0]`（已切换为 HID++ 通知并由工作线程接管），随后已恢复为 `[0,0]` 并还原用户原配置（只剩其 0053/0056 两个映射）
- [x] **SmartShift 真机切换验证**：`devicecheck` 读取到模式 `[2,12]`（棘轮）；写入 `[1,12]` 后设备回读 `[1,12]`（自由滚动）；再写回 `[2,12]` 并回读确认，已恢复原状态
- [x] 新版发布二进制 16 项自动化测试通过，release 构建与 ad-hoc 签名通过，已安装到 `/Applications/Logi Mouse.app`
- [x] **界面截图与视觉检查**：按键配置、双击编辑、设置与权限三个页面截图使用模拟设备数据；列表展示 1–9，鼠标图包含主滚轮、侧键、手势键和拇指滚轮
- [x] **界面“测试”按钮点击验证**：选中 #7 主滚轮阻尼切换键 → 点击“主滚轮阻尼”选项 → 点击“测试”，界面 Toast 显示“已切换主滚轮阻尼：自由滚动（无阻尼）”；再次点击“测试”显示“已切换主滚轮阻尼：棘轮模式（有阻尼）”，主滚轮阻尼恢复原齿感
- [x] **界面映射 + 实体横向拇指滚轮端到端**：在界面选择 #8 拇指滚轮 · 上滚 → “主滚轮阻尼” → 点击“应用映射”，Toast 显示“拇指滚轮 · 上滚 已映射为 切换主滚轮阻尼”，列表 #8 显示“切换主滚轮阻尼”，侧边计数 2 → 3；随后用户实际拨动侧面拇指滚轮，确认**中间主滚轮的棘轮/自由滚动阻尼成功切换**。注意：横向拇指滚轮本身没有阻尼，这里只是用它触发“切换主滚轮阻尼”的动作。
- [x] **测试后恢复**：点击 #8 的“恢复默认”，Toast 显示“拇指滚轮 · 上滚 已恢复默认功能”，界面回读计数恢复为 2、行状态回到“原生横向滚动”；`devicecheck status` 确认拇指滚轮模式回到 `[0,0]`，配置仍只包含用户的 `0053`/`0056` 两项映射；用 `devicecheck ratchet` 将 SMART_SHIFT 恢复为 `[2,12,10]`（棘轮，原始 threshold 12）并回读确认
- [x] **最终构建的权限与运行确认**：最终重建并安装后，重新清掉旧条目，由用户在“输入监控”与“设备控制和数据访问（辅助功能）”中重新添加并打开 `/Applications/Logi Mouse.app` 两项授权；重启后最终安装版正常连接设备，自动恢复两个侧键映射，两项权限均显示已授权
- [x] **菜单栏流程检查**：原生窗口验收程序模拟后台启动、菜单显示窗口、切换登录启动、关闭窗口缩到菜单栏、重新显示以及退出；最小窗口中的单击/双击编辑卡片和设置页面通过截图检查
- [x] **快捷键事件修复**：合成方向键时设置 macOS NumericPad 与 SecondaryFn 标记，覆盖 Ctrl+左右箭头桌面切换；结构和测试通过，实体鼠标触发尚待用户确认

已知限制 / 尚未覆盖：

- 打开网址动作已实现并校验协议，但本次未在实机点击验证（避免打开浏览器或弹出邮件窗口）
- 不提供 DPI、普通滚动速度、SmartShift 力度阈值调节、指针速度等滑块设置；滚轮相关提供横向拇指滚轮上/下动作映射与主滚轮阻尼（棘轮/自由滚动）切换动作，不修改阈值或方向（保留设备原 invert 位）
- 拇指滚轮映射动作按“每次拨动手势触发一次”设计；只映射一个方向时，未映射方向的横向滚动由 `CGEventCreateScrollWheelEvent` 合成——该回退方向的手感本次未单独记录（用户确认了映射方向触发动作成功）；协议层方向已由真实事件确认
- 手势按钮只作为可映射的普通按键使用，不支持官方那种上下左右滑动手势
- 仅支持 macOS；键名覆盖 ANSI 常用字母/数字/符号/F1-F20/方向键/导航键；Media 专用按键不在录制范围
- 左键/右键固定为系统保留，避免影响正常点击
- 官方 Logi Options+ 与本应用不能同时占用 HID++ 接口；彻底替换官方应用需由用户决定退出其登录启动项或卸载
- ad-hoc 签名未公证；重新构建后需刷新 macOS 授权条目（最终重建后已重新完成两项授权）

## 免责声明

本项目是非官方独立实现，与 Logitech 无关联。MX Master、Logitech、Logi Options+ 是其各自权利人的商标。使用本应用造成的按键行为改变由使用者自行负责；应用仅执行你选择的本地快捷键/打开应用/打开网址动作。
