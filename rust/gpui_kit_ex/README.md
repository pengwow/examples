# gpui_kit_ex

一个用于学习 [GPUI Kit](https://github.com/longbridge/gpui-kit) 的独立桌面示例。它把常见的桌面 UI 元素放进同一个可交互的「组件实验台」，重点观察：

- 一个 `Entity` 如何持有并更新应用状态；
- `InputState` 如何通过订阅把输入事件送回所有者；
- `Checkbox`、`Switch`、`RadioGroup` 如何用「受控值 + 请求回调」更新界面；
- 主题切换、对话框和通知如何由 GPUI Kit 的内置设施完成。

## 快速开始

环境要求：Rust stable（本项目在 `rustc 1.100.0` 上开发）、macOS / Linux / Windows 桌面环境，以及可用的图形显示。首次构建需要联网下载 crates，并会编译大量图形依赖，耗时可能从几分钟到十几分钟不等。

在本目录运行：

```bash
cargo run
```

从仓库根目录运行：

```bash
cargo run --manifest-path rust/gpui_kit_ex/Cargo.toml
```

运行测试与格式检查：

```bash
cargo test
cargo fmt --check
```

项目依赖只有 crates.io 发布的 `gpui-kit = "1"`（锁定版本见 [Cargo.lock](Cargo.lock)）。不依赖上游仓库的本地路径，也不需要先克隆上游源码。

## 你会看到什么

打开后是一个约 1000×700 的窗口，使用中文界面和 GPUI Kit 默认主题；窗口最小尺寸为 900×680。

| 区域 / 控件 | 作用 | 学到的机制 |
| --- | --- | --- |
| 右上角「深色模式 / 浅色模式」 | 在亮色与暗色主题间切换 | `cx.theme()` 语义色、`Theme::change`、按主题变化的标签与图标 |
| 姓名输入框 | 输入时问候语立即变化；空白时显示「朋友」 | `Entity<InputState>`、`InputEvent::Change`、`cx.subscribe_in`、保留 `Subscription` |
| 角色单选组 | 在 Rust 开发者、界面设计师、产品经理间选择 | `RadioGroup::selected_index` + `on_change`，模型保存具名 `Role` |
| 「启用通知」复选框 | 控制「应用设置」是否弹出通知 | `Checkbox::checked` + `on_change` 受控模式 |
| 「实时预览」开关 | 关闭后右栏显示提示，不渲染旧问候语 | `Switch::checked` + `on_change`、条件渲染 |
| 「应用设置」按钮 | 增加已应用次数；开启通知时在窗口右上角显示成功提示 | `Button::on_click`、状态变更、`window.push_notification` |
| 「查看摘要…」按钮 | 打开对话框，列出生效中的状态快照 | `window.open_dialog`、`DialogFooter`、`window.close_dialog`，以及 `open_window` 自动挂载的 `Root` |
| 「重置」按钮 | 恢复默认姓名、角色、开关和应用次数（不改变主题） | 程序写回 `InputState::set_value`，并主动同步模型 |

说明：

- 「通知」是 **窗口内通知**，不是操作系统通知中心；它只在窗口内给出反馈。
- 「应用设置」后计数会一直显示在左栏按钮下方，所以即使同时关闭通知和实时预览，仍能确认操作已经发生。
- 输入框为空或只有空白时，界面用「朋友」代替名字，不显示空白问候。
- 主题切换不写入磁盘；应用重启后回到 GPUI Kit 默认主题。
- 按 `Esc` 可关闭摘要对话框；控件支持 GPUI 的键盘焦点与 Tab 导航。

## 学习路线

建议按下面顺序读代码，每读一段就运行并结合窗口观察。

### 1. 入口：一个依赖与三步启动

入口在 [src/main.rs](src/main.rs) 的 `main`：

```rust
gpui_kit::application()
    .with_assets(gpui_kit::assets::Assets)
    .run(|cx| {
        gpui_kit::init(cx);
        gpui_kit::open_window(options, cx, |window, cx| {
            cx.new(|cx| LabView::new(window, cx))
        })
        .detach_and_log_err(cx);
    });
```

顺序很重要：

1. `with_assets(gpui_kit::assets::Assets)` 挂载默认图标资源；缺少它，按钮和提示里的 SVG 图标会显示为空白。
2. `gpui_kit::init(cx)` 初始化 GPUI Kit 的主题、输入、菜单、对话框和通知等全局设施；必须在创建组件视图之前调用。
3. `gpui_kit::open_window` 创建窗口并自动在最外层包一层 `Root`，因此视图内部直接调用 `window.open_dialog`、`window.push_notification` 即可，不需要自己渲染浮层。
4. 窗口在事件循环的后续轮次才真正打开，`open_window` 返回 `Task`；示例用 `.detach_and_log_err(cx)` 保留任务并记录启动错误。

### 2. 状态：把业务值放进纯 Rust 模型

[src/model.rs](src/model.rs) 不依赖 GPUI。`LabModel` 保存姓名、具名角色 `Role`、两个开关值和应用次数；`preview()`、`apply_message()`、`summary_rows()` 都是从这些值派生的展示结果。

这样做的好处：

- 逻辑可以用普通 `#[test]` 验证，不需要启动窗口；
- 角色用 `Role` 枚举保存，单选组的 `usize` 索引只在渲染时通过 `Role::index()` 映射，不让控件位置变成领域状态；
- 视图只负责「何时调用模型」以及「何时 `cx.notify()`」。

### 3. 输入框：保留状态 + 事件订阅

`LabView` 在 [src/main.rs](src/main.rs) 中持有：

```rust
struct LabView {
    name_input: Entity<InputState>,
    model: LabModel,
    _subscriptions: Vec<Subscription>,
}
```

- `InputState` 是由 GPUI Kit 管理的保留实体，用 `cx.new(...)` 创建一次，不能每帧重建。
- 在 `LabView::new` 中用 `cx.subscribe_in(&name_input, window, ...)` 订阅 `InputEvent::Change`，读取 `value()` 写回 `model.name`，再 `cx.notify()`。
- 订阅句柄保存在 `_subscriptions` 中；如果构造完就丢掉，订阅会被释放，界面将不再跟随输入变化。
- `「重置」` 使用 `InputState::set_value(...)`。它按文档 **不会触发** `InputEvent::Change`，所以重置方法先重置模型，再主动把默认值写回输入框，避免两边不一致。

### 4. 受控控件：回调只报告请求值

`Checkbox`、`Switch`、`RadioGroup` 自己不保存业务状态。视图把当前值传进去，并在回调里更新 `LabModel`：

```rust
Switch::new("live-preview")
    .checked(live_preview)
    .label("实时预览")
    .on_change(cx.listener(|this, enabled, _window, cx| {
        this.model.set_live_preview(*enabled);
        cx.notify();
    }));
```

`cx.listener(...)` 把普通回调适配成能访问 `LabView` 事件的监听器；修改模型后必须 `cx.notify()`，视图才会重绘。`Button::on_click` 同样通过 `cx.listener` 进入 `apply_settings`、`open_summary`、`reset` 这些具名方法，保持 `render` 只做声明式组合。

### 5. 主题：语义色，而不是写死的颜色

界面颜色来自 `cx.theme()`，例如 `background`、`foreground`、`muted_foreground`、`border`、`primary`。代码里没有十六进制颜色或 `rgb(...)`。

切换按钮调用：

```rust
let next = if cx.theme().is_dark() {
    ThemeMode::Light
} else {
    ThemeMode::Dark
};
Theme::change(next, None, cx);
```

`Theme::change` 会更新所有窗口，并让 `GroupBox`、`Button`、`Input` 等组件读取到新主题。示例在改变主题后也 `cx.notify()`，使本视图里根据 `is_dark()` 计算出的按钮标签和图标同步刷新。

### 6. 浮层：对话框与通知

- 摘要对话框使用 `window.open_dialog(cx, move |dialog, _window, cx| { ... })`。闭包在对话框层重建时可能再次执行，因此示例只捕获一份 `summary_rows()` 快照，不在构建器里创建持久实体或发副作用。
- 底部「完成」按钮通过 `Button::on_click` 调用 `window.close_dialog(cx)`；标题栏关闭按钮、`Esc` 取消与焦点恢复由对话框组件和 `Root` 处理。
- 通知使用 `Notification::success(...).title(...)` 和 `window.push_notification(note, cx)`；这是应用内通知。是否显示由 `LabModel::notifications_enabled()` 决定。

### 7. 自查清单

遇到界面没有按预期更新时，可以依次检查：

1. 是否先调用了 `gpui_kit::init(cx)`？
2. 是否用 `with_assets(gpui_kit::assets::Assets)` 注册了图标？
3. 修改模型后是否调用了 `cx.notify()`？
4. `InputState`、订阅句柄是否由 `LabView` 持有，而不是在 `render` 里每次重建？
5. 是否用了 `on_change` 得到请求值，却忘了把新值写回模型再渲染？
6. 对话框构建闭包是否足够轻量、幂等？不要在里面重复 `cx.new` 创建有状态组件。

## 文件地图

| 文件 | 内容 |
| --- | --- |
| [Cargo.toml](Cargo.toml) | 包定义、唯一的运行时依赖、可选 `driver` feature |
| [src/main.rs](src/main.rs) | 应用启动、`LabView` 状态与事件、全部界面的声明式渲染 |
| [src/model.rs](src/model.rs) | 纯状态模型、问候语/摘要派生与单元测试 |
| [src/bin/gpu_lab.rs](src/bin/gpu_lab.rs) | 独立的 GPU 动画实验台：可调图元数、帧间隔统计、自动退出 |
| [tools/gpu_probe.py](tools/gpu_probe.py) | macOS 探针：按 PID 读取 `AGXDeviceUserClient` 的 Metal GPU 时间 |
| [tools/metal_compute_bench.swift](tools/metal_compute_bench.swift) | 同一数值递推的 Metal 与 CPU 基准，含逐元素正确性校验 |
| [tools/run_gpu_benchmarks.sh](tools/run_gpu_benchmarks.sh) | 依次重跑帧节奏、GPU 探针与计算基准 |
| [docs/gpu-verification.md](docs/gpu-verification.md) | GPU 使用证据、性能数据、局限与复现命令 |
| [Cargo.lock](Cargo.lock) | 依赖版本锁定 |
| [docs/superpowers/specs/2026-12-18-gpui-kit-lab-design.md](../../docs/superpowers/specs/2026-12-18-gpui-kit-lab-design.md) | 实现前的设计规格（位于仓库 `docs/`） |

## 动手练习

这些练习都不需要改依赖：

1. 在 `Role` 里新增一个角色：补全枚举、`Role::ALL`、`label()`，检查单选组和摘要是否自动跟随。
2. 把 [src/model.rs](src/model.rs) 里的 `DEFAULT_NAME` 改成别的值，运行测试，观察哪些测试需要一起更新。
3. 给右侧增加一个「当前主题」展示，或让摘要对话框里也显示主题名称；注意决定它属于模型还是仅属于呈现层。
4. 用 `InputState::placeholder` 或 `default_value` 调整输入框，再试 `cleanable(true)` 清除按钮；确认清除也会触发模型更新。
5. 把摘要按钮改成声明式 `Dialog::new(cx).trigger(...)`，比较声明式入口和 `window.open_dialog` 的差异。

## 依赖与上游资料

- [GPUI Kit 仓库](https://github.com/longbridge/gpui-kit)（Apache-2.0）与 [GPUI Kit 文档](https://gpui-kit.com)
- [Getting Started](https://gpui-kit.com/docs/getting-started)、[Coding Guides](https://gpui-kit.com/docs/coding-guides)、[Design Guides](https://gpui-kit.com/docs/design-guides)
- 组件文档：[Input](https://gpui-kit.com/component/input)、[Button](https://gpui-kit.com/component/button)、[Dialog](https://gpui-kit.com/component/dialog)、[Notification](https://gpui-kit.com/component/notification)
- 上游最小的单文件启动示例：[examples/hello_world/src/main.rs](https://github.com/longbridge/gpui-kit/blob/main/examples/hello_world/src/main.rs)
- 带保留状态、订阅和 `Root` 浮层的官方 recipe：[examples/ai_recipes/src/settings.rs](https://github.com/longbridge/gpui-kit/blob/main/examples/ai_recipes/src/settings.rs)

本示例的 Rust 源码为学习用途独立编写；`gpui-kit` 及其默认图标（Lucide）由各自的上游项目提供并遵循其许可证。完整依赖许可证可通过 `cargo metadata` 或 `cargo deny` 检查。

## 可选：上游 driver feature

`Cargo.toml` 保留了可选的 `driver` feature，并透传为 `gpui-kit/driver`，用于按上游文档在调试构建中通过脚本驱动真实窗口：

```bash
cargo run --features driver
```

日常学习直接运行 `cargo run` 即可，不需要启用该 feature。driver 的脚本协议见 [GPUI Kit Driver 文档](https://gpui-kit.com/docs/driver)。

## GPU 使用与性能验证

上面的学习示例在 macOS 上由 GPUI 的默认 Metal 渲染器绘制。新增的独立实验台 `gpu_lab` 用来把这件事量化（不影响主示例）：

- **是否用 GPU**：3000 个移动图元时，`ioreg` 中 `gpu_lab` 这个 PID 的 `AGXDeviceUserClient` 客户端报告 `API=Metal`，采样窗口内 `accumulatedGPUTime` 增加 **4863.84 ms / 6609.1 ms = 73.59%**；300 图元为 18.49%，只画背景为 6.16%。GPU 时间随图元数上升，可直接归因到该进程。
- **渲染吞吐**：1200×800 逻辑像素（2400×1600 物理像素）、3000 个移动半透明圆角矩形，两轮各 4 秒均为 240 帧，中位帧间隔 16.665/16.667 ms（**60.00 fps**，60 Hz 刷新上限），0 个 >25 ms 帧。8000 图元时平均回落到约 49 fps，出现 34 个 >25 ms 帧。
- **GPU 比 CPU 快多少**：同一份 4,194,304 个 float32 × 32 轮 `sin/cos` 递推，Metal 墙钟中位 **3.878 ms**；CPU 单线程 **1279.09 ms**（慢 **329.8×**），10 线程 **222.68 ms**（慢 **57.4×**）。输出最大绝对误差 1.19e-7，全部有限。

完整证据、局限（这些数字只代表本机、本负载、本构建）和复现命令见 **[docs/gpu-verification.md](docs/gpu-verification.md)**；原始 JSON 在 [docs/gpu-results/](docs/gpu-results/)。一键重跑：`tools/run_gpu_benchmarks.sh debug docs/gpu-results`。

验证环境的 UI 数据来自 dev 构建；计算基准的 Swift 代码用 `-O` 编译。

## 验证记录

2026-12-18 在 macOS 27.2.1（arm64）、`rustc 1.100.0`、`cargo 1.100.0`、`gpui-kit 1.0.0` 上验证。本机验证使用已下载的本地 Cargo 缓存，所以命令附加了 `--locked --offline`；在联网环境直接运行 README 中的普通 `cargo` 命令即可。

- `cargo fmt --all -- --check`：通过。
- `cargo check --locked --offline`、`cargo build --locked --offline`：通过。
- `cargo test --locked --offline`：7 个测试通过，0 个失败。
- `cargo build --features driver --locked --offline`：通过。
- 使用上游 driver 以 `1000x700` 启动真实原生窗口，逐项操作并读取控件树：输入「小鹏」后预览立即更新；切换角色、通知复选框、实时预览开关、深浅主题；开启通知后「应用设置」显示窗口内通知，关闭通知后仍正确累加计数；摘要对话框正确显示快照，并分别用「完成」与 `Esc` 关闭；「重置」后输入框、单选组、复选框、开关与计数恢复默认，深色主题保持不变；在 `900x680` 最小尺寸下控件未被裁剪。
- 另外以不带 driver 环境变量的普通方式直接启动 `target/debug/gpui_kit_ex`，进程保持运行，未出现启动即退出。
- 尚未在 Windows 或 Linux 实机运行验证。

说明：driver 的截图命令发生在点击后的首帧，动画组件需要先 `wait` 数百毫秒再截图；上面的截图均等待了动画稳定。

### 截图

浅色初始界面（`driver` 实际窗口截图，Retina 2x）：

![浅色初始界面](docs/screenshots/01-light.png)

浅色主题下的摘要对话框（打开时的状态快照）：

![浅色主题下的摘要对话框](docs/screenshots/07-summary.png)

更多验证截图：

- [输入姓名后预览更新](docs/screenshots/02-name.png)
- [关闭通知并应用两次](docs/screenshots/03-applied-no-notification.png)
- [关闭实时预览后的空状态](docs/screenshots/04-preview-off.png)
- [深色主题初始界面](docs/screenshots/05-dark.png)
- [应用设置后的窗口内通知](docs/screenshots/06-notification.png)
- [重置恢复默认值](docs/screenshots/08-reset.png)
- [900x680 最小尺寸下的深色界面](docs/screenshots/09-dark-min-size.png)
