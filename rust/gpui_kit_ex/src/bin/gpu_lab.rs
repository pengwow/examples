//! A GPU load and frame-cadence lab for the GPUI Kit example.
//!
//! This is a separate binary from the interactive `gpui_kit_ex` learning app.
//! It draws a selectable number of moving translucent rounded quads every
//! frame, records the interval between render callbacks, and exits after a
//! requested duration. It does not infer GPU usage: use `tools/gpu_probe.py`
//! alongside it to read this process's Metal GPU time from `ioreg`.

use std::{env, fs, path::PathBuf, time::Instant};

use gpui_kit::{
    AppContext as _, Bounds, Context, IntoElement, ParentElement as _, Render, Styled as _,
    TaskExt as _, TitlebarOptions, Window, WindowBounds, WindowOptions, canvas, fill, hsla, point,
    px, rgb, size,
};

const HELP: &str = "\
gpu_lab — GPUI Kit GPU animation load and frame-cadence probe

USAGE:
    gpu_lab [OPTIONS]

OPTIONS:
    --shapes N       Number of moving translucent quads (default: 3000)
    --shape-size PX  Nominal side length in logical pixels (default: 112)
    --seconds S      Measurement duration after warm-up (default: 6)
    --warmup S       Warm-up before sampling starts (default: 2)
    --width PX       Window width (default: 1200)
    --height PX      Window height (default: 800)
    --out PATH       Write JSON metrics to PATH (default: gpu_lab_result.json)
    -h, --help       Print this help

The result file contains render-callback intervals, not GPU hardware timestamps.
Frame cadence is normally capped by the display's refresh rate.
";

#[derive(Debug, Clone)]
struct Config {
    shapes: usize,
    shape_size: f32,
    seconds: f64,
    warmup: f64,
    width: f32,
    height: f32,
    out: PathBuf,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            shapes: 3000,
            shape_size: 112.,
            seconds: 6.,
            warmup: 2.,
            width: 1200.,
            height: 800.,
            out: PathBuf::from("gpu_lab_result.json"),
        }
    }
}

impl Config {
    fn parse() -> Result<Self, String> {
        let mut config = Self::default();
        let mut args = env::args().skip(1);
        while let Some(arg) = args.next() {
            let mut value = || {
                args.next()
                    .ok_or_else(|| format!("missing value for {arg}"))
            };
            match arg.as_str() {
                "-h" | "--help" => {
                    print!("{HELP}");
                    std::process::exit(0);
                }
                "--shapes" => {
                    config.shapes = value()?
                        .parse()
                        .map_err(|_| "--shapes expects a non-negative integer".to_owned())?;
                }
                "--shape-size" => {
                    config.shape_size = value()?
                        .parse()
                        .map_err(|_| "--shape-size expects a number".to_owned())?;
                }
                "--seconds" => {
                    config.seconds = value()?
                        .parse()
                        .map_err(|_| "--seconds expects a number".to_owned())?;
                }
                "--warmup" => {
                    config.warmup = value()?
                        .parse()
                        .map_err(|_| "--warmup expects a number".to_owned())?;
                }
                "--width" => {
                    config.width = value()?
                        .parse()
                        .map_err(|_| "--width expects a number".to_owned())?;
                }
                "--height" => {
                    config.height = value()?
                        .parse()
                        .map_err(|_| "--height expects a number".to_owned())?;
                }
                "--out" => config.out = PathBuf::from(value()?),
                _ => return Err(format!("unknown argument: {arg}")),
            }
        }
        if config.seconds <= 0. || config.warmup < 0. || config.width <= 0. || config.height <= 0. {
            return Err("seconds/width/height must be positive and warmup non-negative".to_owned());
        }
        if config.shape_size <= 0. {
            return Err("shape-size must be positive".to_owned());
        }
        Ok(config)
    }
}

struct GpuLab {
    config: Config,
    started: Instant,
    previous_render: Option<Instant>,
    samples_ms: Vec<f64>,
    finished: bool,
}

impl GpuLab {
    fn new(config: Config, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let window_handle = window.window_handle();
        // macOS stops or throttles the display link when another application
        // takes focus. This harness can briefly pull focus back to its own
        // window, so reactivate only when this window actually loses focus.
        // Calling activate every tick even while focused would itself cause
        // hitches, so the inactive check is important.
        cx.spawn(async move |_this, cx| {
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(200))
                    .await;
                let active = window_handle
                    .update(cx, |_, window, _| window.is_window_active())
                    .unwrap_or(false);
                if !active {
                    cx.update(|cx| cx.activate(true));
                    let _ = window_handle.update(cx, |_, window, _| window.activate_window());
                }
            }
        })
        .detach();

        Self {
            config,
            started: Instant::now(),
            previous_render: None,
            samples_ms: Vec::new(),
            finished: false,
        }
    }

    /// Record the interval between two render callbacks. Samples start only
    /// after the warm-up window so shader compilation / first-frame setup is
    /// not mixed into the reported cadence.
    fn observe_frame(&mut self, now: Instant) -> bool {
        let since_start = now.duration_since(self.started).as_secs_f64();
        if let Some(previous) = self.previous_render {
            let previous_since_start = previous.duration_since(self.started).as_secs_f64();
            if previous_since_start >= self.config.warmup {
                let ms = now.duration_since(previous).as_secs_f64() * 1000.;
                self.samples_ms.push(ms);
            }
        }
        self.previous_render = Some(now);
        since_start >= self.config.warmup + self.config.seconds
    }

    fn report(&self, scale_factor: f32) -> String {
        let mut sorted = self.samples_ms.clone();
        sorted.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let n = sorted.len();
        let percentile = |fraction: f64| -> f64 {
            if n == 0 {
                return 0.;
            }
            let index = ((n - 1) as f64 * fraction).round() as usize;
            sorted[index]
        };
        let sum: f64 = sorted.iter().sum();
        let mean = if n == 0 { 0. } else { sum / n as f64 };
        let fps = if mean > 0. { 1000. / mean } else { 0. };
        let median_ms = percentile(0.50);
        let fps_from_median = if median_ms > 0. {
            1000. / median_ms
        } else {
            0.
        };
        let frames_over_25ms = self.samples_ms.iter().filter(|&&ms| ms > 25.).count();
        format!(
            concat!(
                "{{\n",
                "  \"schema\": 1,\n",
                "  \"binary\": \"gpu_lab\",\n",
                "  \"pid\": {pid},\n",
                "  \"backend\": \"gpui-kit 1.0.0 / gpui 0.3.0, macOS Apple Metal renderer\",\n",
                "  \"window\": {{\"width_px\": {width}, \"height_px\": {height}, \"scale_factor\": {scale}}},\n",
                "  \"shapes\": {shapes},\n",
                "  \"shape_size_px\": {shape_size},\n",
                "  \"warmup_s\": {warmup},\n",
                "  \"duration_s\": {duration},\n",
                "  \"samples\": {samples},\n",
                "  \"fps_mean_from_arithmetic_mean_interval\": {fps:.3},\n",
                "  \"fps_from_median_interval\": {fps_median:.3},\n",
                "  \"frames_over_25ms\": {long_frames},\n",
                "  \"frame_ms\": {{\"min\": {min_ms:.3}, \"mean\": {mean_ms:.3}, \"median\": {p50:.3}, \"p95\": {p95:.3}, \"p99\": {p99:.3}, \"max\": {max_ms:.3}}},\n",
                "  \"note\": \"Frame intervals are render-callback deltas including vsync waiting and CPU scene encoding; they are not pure GPU execution durations.\"\n",
                "}}\n"
            ),
            pid = std::process::id(),
            width = self.config.width,
            height = self.config.height,
            scale = scale_factor,
            shapes = self.config.shapes,
            shape_size = self.config.shape_size,
            warmup = self.config.warmup,
            duration = self.config.seconds,
            samples = n,
            fps = fps,
            fps_median = fps_from_median,
            long_frames = frames_over_25ms,
            min_ms = sorted.first().copied().unwrap_or(0.),
            mean_ms = mean,
            p50 = percentile(0.50),
            p95 = percentile(0.95),
            p99 = percentile(0.99),
            max_ms = sorted.last().copied().unwrap_or(0.),
        )
    }
}

impl Render for GpuLab {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let now = Instant::now();
        let done = self.observe_frame(now);
        let scale_factor = window.scale_factor() as f32;

        if done && !self.finished {
            self.finished = true;
            let report = self.report(scale_factor);
            if let Err(error) = fs::write(&self.config.out, &report) {
                eprintln!(
                    "gpu_lab: cannot write {}: {error}",
                    self.config.out.display()
                );
                cx.quit();
            } else {
                let mut sorted = self.samples_ms.clone();
                sorted.sort_by(|a, b| a.partial_cmp(b).unwrap());
                let median_ms = sorted
                    .get(sorted.len().saturating_sub(1) / 2)
                    .copied()
                    .unwrap_or(0.);
                let long = self.samples_ms.iter().filter(|&&ms| ms > 25.).count();
                println!(
                    "gpu_lab: wrote {} ({} samples, median {:.2} fps, {} frames > 25 ms)",
                    self.config.out.display(),
                    self.samples_ms.len(),
                    if median_ms > 0. {
                        1000. / median_ms
                    } else {
                        0.
                    },
                    long
                );
                cx.quit();
            }
            return gpui_kit::div();
        }

        // request_animation_frame notifies this view on the next display frame.
        // The canvas below changes appearance every frame, but explicit demand
        // is required because there is no widget state to dirty.
        window.request_animation_frame();

        let started = self.started;
        let shapes = self.config.shapes;
        let base_side = self.config.shape_size;

        gpui_kit::div().size_full().bg(rgb(0x080b14)).child(
            canvas(
                |_, _, _| (),
                move |bounds: Bounds<gpui_kit::Pixels>, _, window, _| {
                    let width: f32 = bounds.size.width.into();
                    let height: f32 = bounds.size.height.into();
                    window.paint_quad(fill(bounds, rgb(0x080b14)));

                    let t = started.elapsed().as_secs_f32();
                    for i in 0..shapes {
                        let fi = i as f32;
                        // Two cheap, deterministic phase offsets spread the
                        // quads across the whole canvas without any RNG.
                        let px_seed = (fi * 12.9898 + 1.3).sin() * 43758.5453;
                        let py_seed = (fi * 78.233 + 2.1).sin() * 12345.6789;
                        let phase_x = px_seed - px_seed.floor();
                        let phase_y = py_seed - py_seed.floor();
                        let speed = 0.23 + ((i % 11) as f32) * 0.037;
                        let side = base_side * (0.55 + phase_x * 0.9);
                        let travel_x = (width - side).max(0.);
                        let travel_y = (height - side).max(0.);
                        let x = ((t * speed + phase_x * std::f32::consts::TAU).sin() * 0.5 + 0.5)
                            * travel_x;
                        let y =
                            ((t * speed * 0.73 + phase_y * std::f32::consts::TAU + phase_x * 3.1)
                                .cos()
                                * 0.5
                                + 0.5)
                                * travel_y;
                        let hue = (phase_x + t * 0.033).fract();
                        let color = hsla(hue, 0.72, 0.57, 0.33);
                        window.paint_quad(
                            fill(
                                Bounds::new(point(px(x), px(y)), size(px(side), px(side))),
                                color,
                            )
                            .corner_radii(side * 0.24),
                        );
                    }
                },
            )
            .size_full(),
        )
    }
}

fn main() {
    let config = match Config::parse() {
        Ok(config) => config,
        Err(error) => {
            eprintln!("gpu_lab: {error}\n\n{HELP}");
            std::process::exit(2);
        }
    };
    let timeout = config.warmup + config.seconds + 30.;

    gpui_kit::application().run(move |cx| {
        gpui_kit::init(cx);
        cx.activate(true);

        let mut options = WindowOptions::default();
        options.window_bounds = Some(WindowBounds::centered(
            None,
            size(px(config.width), px(config.height)),
            cx,
        ));
        options.titlebar = Some(TitlebarOptions {
            title: Some("GPUI Kit GPU Lab".into()),
            ..Default::default()
        });
        options.app_id = Some("gpu_lab".into());

        gpui_kit::open_window(options, cx, move |window, cx| {
            // Without making this new window key, macOS may treat it as an
            // occluded/background window and throttle the display link to
            // ~30 Hz (or pause it), making frame cadence unreproducible.
            window.activate_window();
            println!("GPU_LAB_READY pid={}", std::process::id());
            use std::io::Write as _;
            let _ = std::io::stdout().flush();
            cx.new(|cx| GpuLab::new(config.clone(), window, cx))
        })
        .detach_and_log_err(cx);

        // A safety net: if rendering stops (for example, a hidden window and
        // no display link), still terminate instead of hanging a benchmark.
        cx.spawn(async move |cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_secs_f64(timeout))
                .await;
            // The normal path quits after writing the report, so reaching
            // this timer means the window stopped producing frames. Quit
            // unconditionally: an old output file at the same path must not
            // keep a stalled benchmark alive forever.
            eprintln!("gpu_lab: timed out before producing results");
            cx.update(|cx| cx.quit());
        })
        .detach();
    });
}
