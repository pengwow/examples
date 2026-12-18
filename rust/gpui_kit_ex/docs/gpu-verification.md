# GPU 加速验证：Metal 使用、渲染吞吐与 CPU 对照

验证日期：2026-12-18。机器：Mac16,12，Apple M4（10 个逻辑 CPU 线程），macOS 27.2.1（26B131），arm64；`rustc/cargo 1.100.0`，`gpui-kit 1.0.0`，`gpui 0.3.0`。

这份记录回答两个不同的问题：

1. **这个示例真的把工作交给 GPU 了吗？** —— 看渲染代码路径，并读取操作系统按进程记录的 Metal GPU 时间。
2. **它更快吗？** —— 分两层：GPUI 动画在 60 Hz 刷新上限下能否满帧；同一份高并行数值计算在 Metal 与 CPU 上的耗时差多少。

原始数据都在 [docs/gpu-results/](gpu-results/)，下文数字均来自这些文件。`gpu_lab` 的界面数据来自 **dev 构建（未开 release 优化）**；计算基准的 Swift 代码使用 `-O` 编译。

## 结论先行

| 问题 | 观察 | 结论 |
| --- | --- | --- |
| 用没用 GPU？ | 3000 图元时，`gpu_lab` 自己的进程在 6.609 s 采样窗口内累计了 4.864 s Metal GPU 时间（73.59%）；300 图元为 18.49%，仅清屏为 6.16%。且所有客户端条目都是 `API=Metal`。 | 随图元数量增加的 GPU 工作可归因到这个进程。 |
| 渲染够快吗？ | 1200×800 逻辑像素窗口（2× Retina → 2400×1600 像素），3000 个移动的半透明圆角矩形，两个独立 4 秒测量各 240 帧，中位帧间隔 16.665/16.667 ms ≈ **60.00 fps**，0 个超过 25 ms 的帧。 | 在 60 Hz 刷新上限下满帧；这是“够快”，不是“比 CPU 快多少”的证明。 |
| GPU 比 CPU 快多少？ | 4,194,304 个 float32 做 32 轮 `sin/cos` 递推，5 次取中位：Metal 3.878 ms，CPU 单线程 1279.09 ms，10 线程 222.68 ms。 | 相对本 CPU 参考实现：**单线程 329.8×，10 线程 57.4×**。仅适用于这一计算负载。 |

## 1. GPU 在哪里被调用

`gpui_kit_ex` 使用 crates.io 上默认 feature 的 `gpui-kit = "1"`，没有启用可选的 `gpui-fast` 后端。`cargo tree --locked --offline -p gpui_kit_ex -i gpui_platform_macos` 显示：

```
gpui_platform_macos v0.3.0
└── gpui_platform v0.3.0
    └── gpui-kit v1.0.0
        └── gpui_kit_ex v0.1.0
```

在本地依赖源码（`gpui_platform_macos-0.3.0`、`gpui_platform_apple-0.3.0`）中：

- `gpui_platform_macos/src/gpui_platform_macos.rs:18`：`use gpui_platform_apple::metal_renderer as renderer;`
- `gpui_platform_apple/src/metal_renderer.rs:251`：通过 `MTLCreateSystemDefaultDevice()` 获取 Metal 设备。
- `metal_renderer.rs:461` 的 `MetalRenderer::draw(scene)` 取 `layer.nextDrawable()`，把场景编码到 command buffer，然后 `presentDrawable` + `commit()`（`metal_renderer.rs:502-507`）。
- `metal_renderer.rs:1014` 等函数把图元编码进 Metal；我们新增的 `src/bin/gpu_lab.rs` 用 `canvas` + `window.paint_quad(...)` 每帧提交 3000 个四边形，没有在 CPU 像素缓冲里绘制再上传。

因此默认 macOS 路径是 **Metal 渲染**。但“框架文档说是 GPU”只是代码证据，下面再用系统计数器确认运行时本进程确实在提交 Metal 工作。

## 2. 运行期证据：按进程读取 GPU 时间

工具：[`tools/gpu_probe.py`](../tools/gpu_probe.py)。它在启动被测进程后每 0.25 s 执行一次：

```bash
ioreg -l -w0 -r -c AGXDeviceUserClient
```

在 Apple GPU 驱动暴露的 `AGXDeviceUserClient` 节点里，每条记录同时包含：

- `IOUserClientCreator = "pid 10357, gpu_lab"` —— 客户端属于哪个进程；
- `AppUsage = ({"API"="Metal","accumulatedGPUTime"=4863840166, ...})` —— 该客户端累计提交的 Metal GPU 时间，单位纳秒。

这比系统级 `Device Utilization %` 更适合归因：系统级数字包含 Chrome、WindowServer 等所有进程；`accumulatedGPUTime` 则只汇总指定 PID 的客户端。探针取进程存活期间首个和最后一个有客户端条目的样本，用

```
本进程 GPU 时间占比 = ΔaccumulatedGPUTime / 采样窗口墙钟时间
```

计算。原始条目保存在 [ioreg-heavy-3000.txt](gpu-results/ioreg-heavy-3000.txt)，完整时间序列在每个 `probe-*.json` 的 `samples` 字段。

本次 `--shapes` 是唯一自变量；每个配置都实际渲染 60 fps（`render-*-during-probe.json` 中 240 个 4 秒样本，中位帧间隔约 16.67 ms，0 个 >25 ms 帧）。采样在独立的 1 秒启动/预热 + 4 秒测量进程上进行，探针本身每 0.25 s 读取一次 IORegistry。

| 配置（`--shapes`） | 采样墙钟 | Δ GPU 时间 | GPU 时间占比 | 系统级 `Device Utilization %` 中位（仅旁证） |
| --- | ---: | ---: | ---: | ---: |
| 0：只画背景 | 6615.1 ms | 407.774 ms | 6.16% | 19% |
| 300 个移动矩形 | 6622.2 ms | 1224.435 ms | 18.49% | 38% |
| 3000 个移动矩形 | 6609.1 ms | 4863.840 ms | **73.59%** | 87%（最大 92%） |

原始文件：[probe-bg-only.json](gpu-results/probe-bg-only.json)、[probe-light-300.json](gpu-results/probe-light-300.json)、[probe-heavy-3000.json](gpu-results/probe-heavy-3000.json)。

关键观察：

- 同一个 `gpu_lab` 进程，仅增加绘制的四边形数量，**进程级 GPU 时间就从 0.41 s 增到 4.86 s**（采样窗口约 6.6 s），并且客户端只报告 `API=Metal`。这同时排除了“只有窗口合成器在动、应用没干活”的解释。
- 仅清屏（0 图元）的进程级 GPU 时间占比仍有 6.16%，来自整窗呈现等固定工作；所以 3000 图元的 73.59% 不是“窗口开着就有”的背景值。
- 系统级 `Device Utilization %` 在本机波动很大：背景配置的一次采样中位数 19%，但最大值 97%（其他进程活动）。它只能旁证；**归因结论只依赖按 PID 的 `accumulatedGPUTime`**。
- 按 60 fps 的 16.67 ms 帧预算粗略折算，3000 图元时本进程约 12.3 ms GPU 时间/帧，已接近预算，但 60 fps 仍能保持。这也是 8000 图元开始出现长帧的预期方向。

没有使用 Instruments 的 Metal System Trace：本机只装了 Command Line Tools，`xctrace` 需要完整 Xcode；`powermetrics` 需要 root，本会话无法使用。上面的 IORegistry 计数和 Metal command buffer GPU 时间戳是本次可选工具下最直接的系统证据。

## 3. 渲染吞吐：60 Hz 下的“满帧”实验

程序：[`src/bin/gpu_lab.rs`](../src/bin/gpu_lab.rs)。它：

- 打开 1200×800 逻辑像素窗口（scale factor 2 → 2400×1600 像素），画一块深色背景；
- 每帧绘制 `--shapes` 个半透明圆角矩形，边长为 112 逻辑像素的 0.55–1.45 倍，位置和色相随单调时间变化；每个四边形都走 `window.paint_quad`；
- 用 `window.request_animation_frame()` 请求下一帧，在每个渲染回调入口记录 `Instant`；跳过 `--warmup` 秒后记录 `--seconds` 秒的渲染回调间隔；
- 结束时自动写 JSON 并退出。中位帧间隔用于报告典型帧节奏；同时给出 `mean`、`p95`、`p99`、`max` 和超过 25 ms 的帧数，避免单个长帧被平均值藏起来。

测量时窗口保持前台；macOS 会把后台/被遮挡窗口的 display link 降到 ~30 Hz 或暂停，因此程序在失焦时重新激活窗口，并留出 2.5 秒预热。探针采样和帧节奏测量分开跑，避免 IORegistry 读取本身干扰帧时间。正式数据为两轮独立运行，每轮 4 秒。

| 图元数 | 轮次 | 采样帧数 | 中位帧间隔 | 中位 fps | 算术平均 fps | p95 / p99 / max（ms） | >25 ms 帧 |
| ---: | ---: | ---: | ---: | ---: | ---: | --- | ---: |
| 300 | 1 | 240 | 16.665 ms | 60.007 | 60.004 | 16.768 / 16.823 / 16.933 | 0 |
| 300 | 2 | 240 | 16.668 ms | 59.994 | 60.001 | 16.814 / 16.877 / 16.914 | 0 |
| 3000 | 1 | 240 | 16.665 ms | 60.006 | 60.000 | 16.720 / 16.785 / 16.815 | 0 |
| 3000 | 2 | 240 | 16.667 ms | 60.000 | 60.002 | 16.696 / 16.729 / 16.782 | 0 |
| 8000 | 1 | 198 | 16.707 ms | 59.854 | 49.501 | 34.213 / 50.651 / 51.202 | 34 |
| 8000 | 2 | 197 | 16.665 ms | 60.006 | 49.251 | 34.094 / 50.902 / 50.999 | 34 |

原始文件：[render-300-round1.json](gpu-results/render-300-round1.json)、[render-300-round2.json](gpu-results/render-300-round2.json)、[render-3000-round1.json](gpu-results/render-3000-round1.json)、[render-3000-round2.json](gpu-results/render-3000-round2.json)、[render-8000-round1.json](gpu-results/render-8000-round1.json)、[render-8000-round2.json](gpu-results/render-8000-round2.json)。

如何解读：

- **300 和 3000 图元都是满 60 fps**：240 帧全部在 4 秒内，最大帧间隔 < 17 ms，没有丢帧。这里是 60 Hz 的显示刷新上限，所以不能从“60 fps”推出“超过 60 fps”或“比 CPU 快多少”。
- **3000 图元的 60 fps 不是凭空的**：同一时刻本进程 GPU 活跃占比为 73.59%，明显高于 300 的 18.49%；即负载已经很重但仍守住帧预算。它仍受刷新率上限限制，因此需要第 4 节的独立基准放大差异。
- **8000 图元开始撑不住**：虽然中位帧间隔仍接近 16.7 ms，但每 2–3 帧会拖到约 33–51 ms，算术平均只有约 49 fps，两轮均有 34 个 >25 ms 帧。这说明负载边界在 3000–8000 图元之间，也说明只报中位 fps 会掩盖卡顿。
- 这些是 **dev 构建**的 UI 帧回调间隔，包含 vsync 等待和 CPU 端场景编码；不是纯 GPU 帧时间，也不是 release 构建的性能上限。窗口被遮挡、系统繁忙或其他应用抢占前台都会改变结果。

界面截图（`gpu_lab --shapes 3000`，driver 实际窗口截图，2400×1602）：

![GPU Lab 3000 个移动半透明圆角矩形](gpu-results/gpu-lab-3000.png)

## 4. 同一负载的 Metal vs CPU：计算基准

工具：[`tools/metal_compute_bench.swift`](../tools/metal_compute_bench.swift)，用 `swiftc -O -swift-version 5` 编译，运行时用 Metal 从源码编译 kernel。完整数据：[compute-bench.json](gpu-results/compute-bench.json)，终端摘要：[compute-bench.stdout.txt](gpu-results/compute-bench.stdout.txt)。

负载（CPU 与 GPU 完全相同）：

```
对 4,194,304 个 float32 元素各做 32 轮：
    x ← 0.55·sin(1.37x + 0.19) + 0.45·cos(0.73x − 0.31) + 0.0001
```

- 输入 16 MiB，共 134,217,728 个元素-迭代；输入是固定的、有界且非平凡的数据。
- GPU：每个元素一个 Metal 线程，`threadsPerThreadgroup = 256`，共 16384 个 threadgroup；`MTLComputeCommandEncoder` 提交，`waitUntilCompleted()` 计墙钟；同时读取驱动提供的 `commandBuffer.gpuStartTime/gpuEndTime`。
- CPU 单线程参考：同一个递推、同样的 `sinf/cosf`，用 Swift `-O` 的标量循环。
- CPU 10 线程参考：`DispatchQueue.concurrentPerform` 按连续块拆分到 10 个逻辑 CPU 线程。
- 每项 5 次计时取中位；GPU 计时不含输入缓冲复位和输出校验，CPU 计时只含计算循环；预热不计时。
- 输出逐元素比较（4,194,304 个 float）。

| 实现 | 5 次墙钟中位 | 5 次范围 | 相对 GPU 中位 |
| --- | ---: | ---: | ---: |
| Metal（command buffer 内部 GPU 时间） | 3.284 ms | 3.179–4.658 ms | — |
| Metal（提交到完成墙钟） | **3.878 ms** | 3.735–4.992 ms | 1× |
| CPU 单线程参考 | **1279.09 ms** | 1271.82–1520.21 ms | **慢 329.8×** |
| CPU 10 线程参考 | **222.68 ms** | 213.38–288.84 ms | **慢 57.4×** |

正确性：

- 与 CPU 单线程输出、10 线程输出的 **最大绝对误差均为 1.1920929e-7**（`f32` 量级下的舍入差；判据 `1e-4`，通过）；全部有限（`all_finite: true`）。
- 二者输出均值：CPU 0.9646254503，GPU 0.9646255035；GPU 没有读取 CPU 结果，kernel 在运行时由 Metal 编译并独立计算。

解读与边界：

- 在这个 **sin/cos 密集、完全数据并行** 的负载上，Metal 单次提交的墙钟比标量 CPU 快约 330 倍，比 10 线程 CPU 快约 57 倍；输出校验排除了“GPU 什么也没算”的情况。
- 它是独立的 Metal compute 微基准，**不是 GPUI 渲染路径的加速比**。GPUI 渲染的证据是第 1–3 节：默认 macOS Metal renderer，3000 图元时进程级 GPU 时间随负载上升，并在 60 Hz 下满帧。两组实验使用同一块 Apple M4 GPU，但解决的问题不同：前者证明“GPU 参与且有明显吞吐优势”，后者证明“界面管线确实用了 GPU 并在重负载下守住刷新率”。
- 这个数字不能外推到所有 CPU 算法：CPU 参考是标量 Swift + `sinf/cosf`，没有手写 NEON、vForce/Accelerate 或针对该递推的代数优化；GPU 的优势来自大规模数据并行与正弦/余弦的专用吞吐。对小数据、以控制流/分支为主或内存受限的负载，加速比会不同，甚至可能更慢。GPU 墙钟包含提交与等待，没包含 16 MiB 输入复位；把它算进去也不会改变 330×/57× 的数量级。
- 只测了本机 macOS；没有 Windows/Linux 或不同 GPU 的结果。

## 5. 复现

在本目录（`rust/gpui_kit_ex`）执行。本机 Cargo 缓存位于仓库根的 `.cargo-home`，因此前两条 `export` 是本机环境；联网环境直接去掉 `--offline` 即可。

```bash
export CARGO_HOME=/Volumes/ExtDisk/workspace/codes/examples/.cargo-home
export CARGO_TARGET_DIR="$PWD/target"

# 1) 一键重跑全部（构建 gpu_lab、编译 Swift、两轮帧节奏、三次 GPU 探针、计算基准）
tools/run_gpu_benchmarks.sh debug docs/gpu-results

# 或者单独跑：
cargo build --bin gpu_lab --locked --offline
./target/debug/gpu_lab --shapes 3000 --seconds 4 --warmup 2.5 --out /tmp/gpu-lab-3000.json

# 2) 按 PID 采样 GPU 时间（前台窗口；需 macOS；每次约 8 秒）
python3 tools/gpu_probe.py --label heavy-3000 --out-dir /tmp/gpu-probe \
  --interval 0.25 --global-util -- ./target/debug/gpu_lab --shapes 3000 \
  --seconds 4 --warmup 2.5 --out /tmp/gpu-probe/render.json
# 看 /tmp/gpu-probe/probe-heavy-3000.json 中的 delta_gpu_ms、sampled_wall_ms
# 以及 ioreg-heavy-3000.txt 中 API=Metal 的原始条目。

# 3) 编译并运行 Metal vs CPU 基准
mkdir -p target/swift-module-cache target/clang-module-cache
CLANG_MODULE_CACHE_PATH="$PWD/target/clang-module-cache" swiftc -O -swift-version 5 \
  -module-cache-path "$PWD/target/swift-module-cache" \
  tools/metal_compute_bench.swift -o target/metal_compute_bench
./target/metal_compute_bench --count 4194304 --iterations 32 --trials 5 \
  --out "$PWD/docs/gpu-results/compute-bench.json"
```

注意：

- `gpu_lab` 只有在前台时才有稳定的 60 Hz display link；`run_gpu_benchmarks.sh` 会逐个前台运行并预热 2.5 秒。不要同时编译、下载或跑其他 GPU 重任务。
- `ioreg`/`AGXDeviceUserClient` 字段是 Apple 平台实现细节，非公开稳定 API；本次在 macOS 27.2.1 实测有效。Linux/Windows 需各自的 GPU 查询工具，未验证。
- `tools/gpu_probe.py` 的 `gpu_busy_ratio_in_sampled_window` 是采样窗口内的进程级 GPU 时间/墙钟比，不是系统“GPU 利用率”，也不是帧延迟；首尾样本之间才计入，进程启动和退出的极短边缘不覆盖。
- 结果里 `fps_mean_from_arithmetic_mean_interval` 对长帧敏感，`fps_from_median_interval` 描述典型帧；本报告在 8000 图元处特意两者都列，避免用中位 fps 掩盖丢帧。
