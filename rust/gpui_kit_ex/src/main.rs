mod model;

use gpui_kit::component::{
    ActiveTheme as _, Icon, IconName, Sizable as _, StyledExt as _, Theme, ThemeColor, ThemeMode,
    WindowExt as _,
    alert::Alert,
    button::{Button, ButtonVariants as _},
    checkbox::Checkbox,
    dialog::DialogFooter,
    group_box::{GroupBox, GroupBoxVariants as _},
    input::{Input, InputEvent, InputState},
    label::Label,
    notification::Notification,
    radio::RadioGroup,
    switch::Switch,
};
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, IntoElement, ParentElement as _, Render,
    Styled as _, Subscription, TaskExt as _, TitlebarOptions, Window, WindowBounds, WindowOptions,
    div, px, size,
};

use crate::model::{LabModel, Role};

/// The only retained application view in this example.
///
/// `LabModel` owns the values. `name_input` owns the text-editing engine that
/// GPUI Kit's `InputState` needs, while `_subscriptions` keeps the bridge from
/// that entity to this view alive for as long as the view lives.
struct LabView {
    name_input: Entity<InputState>,
    model: LabModel,
    _subscriptions: Vec<Subscription>,
}

impl LabView {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let model = LabModel::new();
        let initial_name = model.name().to_owned();
        let name_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("输入你的名字")
                .default_value(initial_name.clone())
                .clean_on_escape()
        });

        let subscription = cx.subscribe_in(
            &name_input,
            window,
            |this, input, event: &InputEvent, _window, cx| {
                if matches!(event, InputEvent::Change) {
                    let value = input.read(cx).value();
                    if this.model.name() != &*value {
                        this.model.set_name(value.to_string());
                        cx.notify();
                    }
                }
            },
        );

        Self {
            name_input,
            model,
            _subscriptions: vec![subscription],
        }
    }

    fn toggle_theme(&mut self, cx: &mut Context<Self>) {
        let next = if cx.theme().is_dark() {
            ThemeMode::Light
        } else {
            ThemeMode::Dark
        };
        Theme::change(next, None, cx);
        cx.notify();
    }

    fn apply_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.model.apply();

        if self.model.notifications_enabled() {
            window.push_notification(
                Notification::success(self.model.apply_message()).title("实验设置已应用"),
                cx,
            );
        }

        cx.notify();
    }

    fn reset(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.model.reset();
        let default_name = self.model.name().to_owned();

        // `set_value` replaces the editor text without emitting `InputEvent::Change`,
        // so the owner updates both sides here and notifies once.
        self.name_input.update(cx, |input, cx| {
            input.set_value(default_name, window, cx);
        });

        cx.notify();
    }

    fn open_summary(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rows = self.model.summary_rows();

        // The builder may be called again when the dialog layer rebuilds. Keep it
        // idempotent by rendering a plain snapshot captured when the dialog opens.
        window.open_dialog(cx, move |dialog, _window, cx| {
            let theme = cx.theme().colors;

            dialog
                .title("当前实验状态")
                .child(
                    Label::new("这是打开摘要时的状态快照。")
                        .id("summary-caption")
                        .text_sm()
                        .text_color(theme.muted_foreground),
                )
                .child(
                    gpui_kit::component::v_flex()
                        .gap_3()
                        .children(rows.iter().map(|(label, value)| {
                            gpui_kit::component::h_flex()
                                .items_start()
                                .gap_4()
                                .child(
                                    div()
                                        .w_20()
                                        .flex_none()
                                        .text_sm()
                                        .text_color(theme.muted_foreground)
                                        .child(*label),
                                )
                                .child(div().flex_1().min_w_0().text_sm().child(value.clone()))
                        })),
                )
                .footer(
                    DialogFooter::new().child(
                        Button::new("close-summary")
                            .primary()
                            .label("完成")
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    ),
                )
        });
    }

    fn render_header(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().colors;
        let is_dark = cx.theme().is_dark();
        let (theme_icon, theme_label) = if is_dark {
            (IconName::Sun, "浅色模式")
        } else {
            (IconName::Moon, "深色模式")
        };

        gpui_kit::component::h_flex()
            .flex_none()
            .w_full()
            .justify_between()
            .gap_4()
            .px_6()
            .py_5()
            .border_b_1()
            .border_color(theme.border)
            .child(
                gpui_kit::component::v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_1()
                    .child(
                        Label::new("GPUI Kit 组件实验台")
                            .id("app-title")
                            .text_2xl()
                            .font_semibold(),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_color(theme.muted_foreground)
                            .child("一个窗口，串起输入、选择、受控值、主题与浮层。"),
                    ),
            )
            .child(
                Button::new("toggle-theme")
                    .outline()
                    .flex_none()
                    .icon(theme_icon)
                    .label(theme_label)
                    .on_click(cx.listener(|this, _event, _window, cx| this.toggle_theme(cx))),
            )
    }

    fn render_controls(&self, theme: ThemeColor, cx: &mut Context<Self>) -> impl IntoElement {
        let role_index = Some(self.model.role().index());
        let notifications = self.model.notifications_enabled();
        let live_preview = self.model.live_preview_enabled();
        let applied_count = self.model.applied_count();

        gpui_kit::component::v_flex()
            .w_96()
            .flex_none()
            .gap_4()
            .child(
                gpui_kit::component::v_flex()
                    .gap_1()
                    .child(
                        Label::new("动手试试")
                            .id("controls-title")
                            .text_lg()
                            .font_semibold(),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_color(theme.muted_foreground)
                            .child("修改控件，观察右侧预览、摘要和通知如何响应。"),
                    ),
            )
            .child(
                GroupBox::new()
                    .outline()
                    .w_full()
                    .child(
                        gpui_kit::component::v_flex()
                            .gap_2()
                            .child(
                                Label::new("你的名字")
                                    .id("name-label")
                                    .text_sm()
                                    .font_medium(),
                            )
                            .child(
                                Input::new(&self.name_input)
                                    .cleanable(true)
                                    .aria_label("你的名字"),
                            ),
                    )
                    .child(
                        gpui_kit::component::v_flex()
                            .gap_2()
                            .child(
                                Label::new("你的角色")
                                    .id("role-label")
                                    .text_sm()
                                    .font_medium(),
                            )
                            .child(
                                RadioGroup::horizontal("role")
                                    .children(Role::ALL.map(Role::label))
                                    .selected_index(role_index)
                                    .on_change(cx.listener(|this, index, _window, cx| {
                                        let Some(role) = Role::from_index(*index) else {
                                            return;
                                        };
                                        if this.model.role() != role {
                                            this.model.set_role(role);
                                            cx.notify();
                                        }
                                    })),
                            ),
                    )
                    .child(
                        gpui_kit::component::v_flex()
                            .gap_3()
                            .child(
                                Checkbox::new("notifications")
                                    .checked(notifications)
                                    .label("启用通知")
                                    .on_change(cx.listener(|this, enabled, _window, cx| {
                                        this.model.set_notifications(*enabled);
                                        cx.notify();
                                    })),
                            )
                            .child(
                                Switch::new("live-preview")
                                    .checked(live_preview)
                                    .label("实时预览")
                                    .on_change(cx.listener(|this, enabled, _window, cx| {
                                        this.model.set_live_preview(*enabled);
                                        cx.notify();
                                    })),
                            ),
                    )
                    .child(
                        gpui_kit::component::h_flex()
                            .gap_2()
                            .flex_wrap()
                            .child(
                                Button::new("apply-settings")
                                    .primary()
                                    .icon(IconName::RefreshCw)
                                    .label("应用设置")
                                    .on_click(cx.listener(|this, _event, window, cx| {
                                        this.apply_settings(window, cx);
                                    })),
                            )
                            .child(
                                Button::new("open-summary")
                                    .outline()
                                    .icon(IconName::Settings)
                                    .label("查看摘要…")
                                    .on_click(cx.listener(|this, _event, window, cx| {
                                        this.open_summary(window, cx);
                                    })),
                            )
                            .child(
                                Button::new("reset-lab")
                                    .outline()
                                    .icon(IconName::Undo)
                                    .label("重置")
                                    .on_click(cx.listener(|this, _event, window, cx| {
                                        this.reset(window, cx);
                                    })),
                            ),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(format!(
                                "已应用 {applied_count} 次。通知显示在窗口右上角；实时预览只控制右栏。"
                            )),
                    ),
            )
    }

    fn render_live_state(&self, theme: ThemeColor) -> AnyElement {
        let Some(greeting) = self.model.preview() else {
            return Alert::info(
                "preview-paused",
                "实时预览已关闭。打开左侧的「实时预览」开关，即可继续观察状态变化。",
            )
            .into_any_element();
        };

        gpui_kit::component::v_flex()
            .gap_4()
            .child(
                gpui_kit::component::h_flex()
                    .gap_2()
                    .child(
                        Icon::new(IconName::CircleCheck)
                            .small()
                            .text_color(theme.primary),
                    )
                    .child(div().text_sm().font_medium().child("实时内容")),
            )
            .child(div().text_xl().font_semibold().child(greeting))
            .child(
                div()
                    .text_sm()
                    .text_color(theme.muted_foreground)
                    .child(format!(
                        "通知：{} · 已应用 {} 次",
                        self.model.notifications_label(),
                        self.model.applied_count()
                    )),
            )
            .into_any_element()
    }

    fn render_preview(&self, theme: ThemeColor) -> impl IntoElement {
        gpui_kit::component::v_flex()
            .flex_1()
            .min_w_0()
            .gap_4()
            .child(
                gpui_kit::component::v_flex()
                    .gap_1()
                    .child(
                        Label::new("实时预览")
                            .id("preview-title")
                            .text_lg()
                            .font_semibold(),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_color(theme.muted_foreground)
                            .child("预览随左侧状态即时变化；关闭开关后显示空状态。"),
                    ),
            )
            .child(
                GroupBox::new()
                    .outline()
                    .w_full()
                    .child(self.render_live_state(theme))
                    .child(
                        div()
                            .border_t_1()
                            .border_color(theme.border)
                            .pt_4()
                            .text_sm()
                            .text_color(theme.muted_foreground)
                            .child(
                                "学习提示：输入框由 Entity<InputState> 保存文本，通过 InputEvent::Change 订阅；其他控件把请求值交回所有者，再由 cx.notify() 触发重绘。",
                            ),
                    ),
            )
    }
}

impl Render for LabView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().colors;

        gpui_kit::component::v_flex()
            .size_full()
            .bg(theme.background)
            .text_color(theme.foreground)
            .child(self.render_header(cx))
            .child(
                gpui_kit::component::h_flex()
                    .w_full()
                    .flex_1()
                    .min_h_0()
                    .items_start()
                    .gap_6()
                    .p_6()
                    .child(self.render_controls(theme, cx))
                    .child(self.render_preview(theme)),
            )
    }
}

fn window_options(cx: &App) -> WindowOptions {
    let mut options = WindowOptions::default();
    options.window_bounds = Some(WindowBounds::centered(None, size(px(1000.), px(700.)), cx));
    options.window_min_size = Some(size(px(900.), px(680.)));
    options.titlebar = Some(TitlebarOptions {
        title: Some("GPUI Kit 组件实验台".into()),
        ..Default::default()
    });
    options.app_id = Some("gpui_kit_ex".into());
    options
}

fn main() {
    gpui_kit::application()
        .with_assets(gpui_kit::assets::Assets)
        .run(|cx| {
            // Must run before creating any component-backed view.
            gpui_kit::init(cx);

            let options = window_options(cx);
            gpui_kit::open_window(options, cx, |window, cx| {
                cx.new(|cx| LabView::new(window, cx))
            })
            .detach_and_log_err(cx);
        });
}
