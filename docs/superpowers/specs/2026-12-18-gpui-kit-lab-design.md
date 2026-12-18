# GPUI Kit 交互式组件实验台设计

- 日期：2026-12-18
- 状态：已获用户确认并按此实现、验证（2026-12-18）
- 目标目录：`rust/gpui_kit_ex`

## 1. 目标与范围

在 `rust/gpui_kit_ex` 建立一个独立的 Rust 桌面应用，以最小但完整的交互式实验台学习 [gpui-kit](https://github.com/longbridge/gpui-kit) 1.x 的安装、初始化、组件状态、事件订阅、主题切换与浮层机制。

范围：

- 只依赖 crates.io 发布的 `gpui-kit = "1"`，不依赖上游源码路径。
- 创建一个原生窗口，提供输入框、单选组、复选框、开关、按钮、提示、对话框和通知。
- 所有可见状态都能在界面中看到；状态变化遵循“单一所有者 + 受控值 + `cx.notify()`”。
- 提供中文 README，说明安装、启动、操作和关键 API，并链接上游文档与许可证。

不在本次范围：

- 数据库、文件持久化、网络请求、账号系统等业务功能。
- 多个窗口、多个业务功能 crate、复杂主题编辑器或自定义设计系统。
- Windows/Linux 实机验证；本次仅在当前 macOS 环境验证，代码保持跨平台 API 用法。

## 2. 技术方案

### 2.1 工程与启动

`Cargo.toml` 使用 Rust 2024 edition，包名为 `gpui_kit_ex`，依赖只有 `gpui-kit = "1"`。保留可选 `driver` feature，透传至 `gpui-kit/driver`，供上游原生驱动调试使用，不改变默认运行路径。

启动流程：

1. 通过 `gpui_kit::application().with_assets(gpui_kit::assets::Assets)` 创建应用并挂载默认图标。
2. 在回调中先调用 `gpui_kit::init(cx)`。
3. 用 `gpui_kit::open_window` 创建窗口；它自动在视图外包一层 `Root`，以支持对话框、通知等浮层。
4. 启动任务通过 `.detach_and_log_err(cx)` 处理错误，因为窗口创建在事件循环的后续轮次完成。

### 2.2 状态所有权

`LabView` 是唯一持有应用状态的 `Entity`：

- `name: Entity<InputState>`：输入框自己的保留状态。
- `role: Role`：模型保存具名角色，渲染时映射到单选组的稳定选项索引；索引只属于控件呈现层。
- `notifications: bool`：是否启用通知。
- `live_preview: bool`：是否显示实时预览。
- `applied_count: usize`：已应用次数，用于显示动作确实发生。
- `_subscriptions: Vec<Subscription>`：保留输入框订阅，防止句柄在构造结束后被释放。
- 主题模式从当前 `Theme` 读取，切换时调用 `Theme::change`，不复制一份可能漂移的主题状态。

另设不依赖 GPUI 的纯状态模型，承载默认值、角色标签、问候语和重置/应用等转换；`LabView` 只负责把 GPUI 事件映射到模型并通知渲染。表单控件的 `on_change` 回调只报告期望值，随后由所有者更新模型并 `cx.notify()`。

### 2.3 界面结构

窗口约 1000×700，使用主题语义色和 rem 间距，保证较窄窗口可用：

- **顶部栏**：标题“GPUI Kit 组件实验台”、一行说明、右侧主题切换按钮（图标 + “深色模式/浅色模式”）。
- **左栏「动手试试」**：
  - 姓名输入框：占位提示、可清除；默认值为 `GPUI Kit`。
  - 角色单选组：Rust 开发者、界面设计师、产品经理。
  - 复选框：启用通知。
  - 开关：实时预览。
  - 操作区：「应用设置」主按钮触发通知并增加已应用次数；「查看摘要」打开当前状态对话框；「重置」恢复默认值。
- **右栏「实时预览」**：
  - 开启实时预览时，展示带角色的中文问候语、当前通知偏好和已应用次数。
  - 关闭时只显示明确的空状态说明，不残留旧预览。
  - 底部放置一条简短学习提示，说明输入订阅和受控回调各自的作用。
- **浮层**：摘要对话框列出当前值，并通过显式关闭按钮/`DialogClose` 关闭；应用设置后用通知反馈。

不引入侧边栏、数据表格、图表等与学习目标无关的组件。

### 2.4 事件与 API 约束

- 输入框：`InputState` 由 `cx.new` 创建，`LabView::new` 中通过 `cx.subscribe_in` 订阅 `InputEvent::Change`，读取 `state.read(cx).value()` 并同步到模型。
- 受控控件：Checkbox、Switch 使用 `.checked(...)` + `.on_change(cx.listener(...))`；RadioGroup 使用 `.selected_index(...)` + `.on_change(cx.listener(...))`。
- 按钮：使用 `Button::new(稳定 ID)` + `.on_click(...)`；重置通过 `InputState::set_value` 写回输入框，并同步模型与订阅快照，避免界面和模型不一致。
- 对话框：调用 `window.open_dialog(cx, ...)`，仅使用当前版本公开 API；关闭用 `window.close_dialog(cx)` 或组件的关闭部件。
- 通知：调用 `window.push_notification(...)`，通知内容来自当前状态。
- 主题：调用 `Theme::change(mode, None, cx)`；显示值来自当前主题模式。
- 不硬编码十六进制颜色；颜色使用 `cx.theme()`，间距/尺寸使用 GPUI 的 rem 辅助方法。
- 不创建渲染期间的副作用，不在 `render` 中修改状态或发通知。

实现前先从 crates.io 依赖源码或官方文档核对每个方法的真实签名，不按旧版示例猜测。若当前版本某个非核心效果（例如主题按钮图标）与 API 不匹配，改用等价、简单且已确认可用的表达，并在 README 中记录实际实现。

### 2.5 错误处理

本示例没有文件、网络或用户数据写入，不需要业务错误页。启动窗口的 `Task` 使用 `detach_and_log_err` 报告失败；状态转换保证索引始终在角色范围内，重置后同步输入框与模型。若编译或原生启动失败，应修复到可以启动，或在无法继续时明确报告阻塞原因，不把“编译成功”当作“窗口已启动”。

## 3. 验证与验收

1. `cargo fmt --check` 通过。
2. `cargo test` 通过；至少覆盖默认状态、角色变更、应用次数、重置和关闭预览时的展示结果。
3. `cargo check` / `cargo build` 通过，依赖锁定在 `Cargo.lock`。
4. 实际启动原生窗口并取得截图；检查窗口内容非空、布局无溢出或截断。
5. 在真实窗口中检查关键交互：输入文字更新预览、修改角色与开关/复选框、切换主题、打开并关闭摘要对话框、应用设置出现通知、重置恢复默认值；至少保留截图或驱动日志作为证据。
6. README 的启动命令与当前工程一致，包含常见首次构建耗时提示，并注明实测环境与未覆盖平台。

## 4. 交付物

- `rust/gpui_kit_ex/Cargo.toml`、`Cargo.lock`、源码与测试。
- `rust/gpui_kit_ex/README.md`：项目说明、前置环境、启动/测试命令、功能地图、关键代码路径、上游资料与许可证。
- 本设计文档，以及验证时生成的必要截图（如仓库需要保留，放在 `rust/gpui_kit_ex/docs/`）。

## 5. 官方资料与归属

实现仅参考官方公开资料和 crates.io 发布包：

- 项目主页：<https://github.com/longbridge/gpui-kit>
- 文档入口：<https://gpui-kit.com>
- 入门：<https://gpui-kit.com/docs/getting-started>
- 组件文档：<https://gpui-kit.com/component/input>、<https://gpui-kit.com/component/dialog> 等
- 官方最小示例与 recipe：上游仓库 `examples/hello_world`、`examples/ai_recipes`

软件源码与官方代码示例遵循 Apache-2.0；本示例为学习用途自行编写，并在 README 中标注上游项目及文档来源，不复制受 CC BY 4.0 约束的大段说明文字。
