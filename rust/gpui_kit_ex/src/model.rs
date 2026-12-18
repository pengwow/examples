//! Application state and its pure transitions.
//!
//! Keeping this logic independent of GPUI makes the learning example easier to
//! test: the view decides *when* something happened, and the model decides
//! *what* the new state is.

pub const DEFAULT_NAME: &str = "GPUI Kit";

/// The role selected in the radio group.
///
/// The model stores the named role; its position in [`Role::ALL`] is only the
/// presentation index used by `RadioGroup`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    RustDeveloper,
    UiDesigner,
    ProductManager,
}

impl Default for Role {
    fn default() -> Self {
        Self::RustDeveloper
    }
}

impl Role {
    pub const ALL: [Role; 3] = [Role::RustDeveloper, Role::UiDesigner, Role::ProductManager];

    pub const fn label(self) -> &'static str {
        match self {
            Role::RustDeveloper => "Rust 开发者",
            Role::UiDesigner => "界面设计师",
            Role::ProductManager => "产品经理",
        }
    }

    pub fn index(self) -> usize {
        Self::ALL
            .iter()
            .position(|role| *role == self)
            .expect("every Role variant is listed in Role::ALL")
    }

    pub fn from_index(index: usize) -> Option<Self> {
        Self::ALL.get(index).copied()
    }
}

/// Everything the lab asks the user to edit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LabModel {
    name: String,
    role: Role,
    notifications: bool,
    live_preview: bool,
    applied_count: usize,
}

impl Default for LabModel {
    fn default() -> Self {
        Self {
            name: DEFAULT_NAME.to_owned(),
            role: Role::default(),
            notifications: true,
            live_preview: true,
            applied_count: 0,
        }
    }
}

impl LabModel {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn role(&self) -> Role {
        self.role
    }

    pub fn notifications_enabled(&self) -> bool {
        self.notifications
    }

    pub fn live_preview_enabled(&self) -> bool {
        self.live_preview
    }

    pub fn applied_count(&self) -> usize {
        self.applied_count
    }

    pub fn set_name(&mut self, name: impl Into<String>) {
        self.name = name.into();
    }

    pub fn set_role(&mut self, role: Role) {
        self.role = role;
    }

    pub fn set_notifications(&mut self, enabled: bool) {
        self.notifications = enabled;
    }

    pub fn set_live_preview(&mut self, enabled: bool) {
        self.live_preview = enabled;
    }

    /// Records one application of the current settings and returns the new
    /// total.
    pub fn apply(&mut self) -> usize {
        self.applied_count += 1;
        self.applied_count
    }

    /// Restores every value, including the applied counter, to its default.
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// The name shown in prose. A blank input still produces a readable
    /// greeting.
    pub fn display_name(&self) -> &str {
        let trimmed = self.name.trim();
        if trimmed.is_empty() {
            "朋友"
        } else {
            trimmed
        }
    }

    pub fn notifications_label(&self) -> &'static str {
        if self.notifications {
            "已开启"
        } else {
            "已关闭"
        }
    }

    pub fn live_preview_label(&self) -> &'static str {
        if self.live_preview {
            "已开启"
        } else {
            "已关闭"
        }
    }

    /// The greeting shown in the live preview, or `None` when the preview is
    /// switched off.
    pub fn preview(&self) -> Option<String> {
        self.live_preview.then(|| {
            format!(
                "你好，{}！你正在以「{}」的视角探索 GPUI Kit。",
                self.display_name(),
                self.role.label()
            )
        })
    }

    /// The message used for the in-app notification after [`Self::apply`].
    pub fn apply_message(&self) -> String {
        format!(
            "已按「{}」视角应用设置，这是第 {} 次。",
            self.role.label(),
            self.applied_count
        )
    }

    /// Key/value rows shown in the summary dialog.
    pub fn summary_rows(&self) -> Vec<(&'static str, String)> {
        vec![
            ("姓名", self.display_name().to_owned()),
            ("角色", self.role.label().to_owned()),
            ("通知", self.notifications_label().to_owned()),
            ("实时预览", self.live_preview_label().to_owned()),
            ("已应用", format!("{} 次", self.applied_count)),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_describe_a_ready_lab() {
        let model = LabModel::new();

        assert_eq!(model.name(), DEFAULT_NAME);
        assert_eq!(model.role(), Role::RustDeveloper);
        assert!(model.notifications_enabled());
        assert!(model.live_preview_enabled());
        assert_eq!(model.applied_count(), 0);
        assert_eq!(
            model.preview().as_deref(),
            Some("你好，GPUI Kit！你正在以「Rust 开发者」的视角探索 GPUI Kit。")
        );
    }

    #[test]
    fn role_index_round_trips_and_rejects_unknown_values() {
        for (index, role) in Role::ALL.into_iter().enumerate() {
            assert_eq!(role.index(), index);
            assert_eq!(Role::from_index(index), Some(role));
        }
        assert_eq!(Role::from_index(Role::ALL.len()), None);
    }

    #[test]
    fn greeting_trims_the_name_and_handles_blank_input() {
        let mut model = LabModel::default();
        model.set_name("  小鹏  ");
        assert!(model.preview().unwrap().starts_with("你好，小鹏！"));

        model.set_name("   ");
        assert_eq!(model.display_name(), "朋友");
        assert!(model.preview().unwrap().starts_with("你好，朋友！"));
    }

    #[test]
    fn live_preview_off_returns_no_greeting() {
        let mut model = LabModel::default();
        model.set_live_preview(false);

        assert_eq!(model.preview(), None);
        assert_eq!(model.live_preview_label(), "已关闭");
    }

    #[test]
    fn apply_counts_each_action_and_message_matches_role() {
        let mut model = LabModel::default();
        model.set_role(Role::UiDesigner);

        assert_eq!(model.apply(), 1);
        assert_eq!(model.apply(), 2);
        assert_eq!(model.applied_count(), 2);
        assert!(model.apply_message().contains("界面设计师"));
        assert!(model.apply_message().contains("第 2 次"));
    }

    #[test]
    fn reset_restores_defaults_and_clears_the_counter() {
        let mut model = LabModel::default();
        model.set_name("临时名字");
        model.set_role(Role::ProductManager);
        model.set_notifications(false);
        model.set_live_preview(false);
        model.apply();

        model.reset();

        assert_eq!(model, LabModel::default());
        assert_eq!(model.applied_count(), 0);
    }

    #[test]
    fn summary_rows_mirror_current_values() {
        let mut model = LabModel::default();
        model.set_name("  Ada  ");
        model.set_role(Role::ProductManager);
        model.set_notifications(false);
        model.apply();

        let rows = model.summary_rows();
        assert_eq!(rows[0], ("姓名", "Ada".to_owned()));
        assert_eq!(rows[1], ("角色", "产品经理".to_owned()));
        assert_eq!(rows[2], ("通知", "已关闭".to_owned()));
        assert_eq!(rows[3], ("实时预览", "已开启".to_owned()));
        assert_eq!(rows[4], ("已应用", "1 次".to_owned()));
    }
}
