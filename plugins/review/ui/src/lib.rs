rust_i18n::i18n!("locales", fallback = "en");

pub mod controller;
mod diff_overlay;
mod diff_overlay_types;
mod inspector;
mod inspector_types;
mod monthly_report;
mod runtime_api;
mod template_editor;

pub use controller::{
    BranchReviewMode, CommentSelection, ReviewContext, ReviewController,
    export_file_bytes_with_host, export_markdown_bytes_to_downloads,
    extract_code_excerpt_from_full_patch, extract_code_excerpt_from_rows,
    extract_code_excerpt_from_source_lines, extract_excerpts_async, format_review_repo_breadcrumb,
    join_safe_submodule_dir, open_markdown_preview_dialog, smart_default_verdict,
    submodule_relative_path,
};
pub use diff_overlay::{diff_popover_header_label, render_review_gutter_popover};
pub use diff_overlay_types::*;
pub use inspector::render_review_bar_pane_parts;
pub use inspector_types::*;
pub use monthly_report::export::{format_monthly_report_csv_bytes, format_monthly_report_markdown};
pub use monthly_report::merge::merge_reviews_into_monthly_report;
pub use monthly_report::types::*;
pub use runtime_api::*;
pub use template_editor::{
    ReviewTemplateEditorView, TemplateEditorTab, TemplatePreviewMode, open_review_template_editor,
};

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use githunk_plugin_api::{
    ActivationPolicy, ActivePluginRegistrar, CloseBlocker, CloseGuard, CloseGuardScope,
    CodeMenuContext, CodeViewExtension, CommandMarker, CommandProvider, CommandSpec, DiffAnchor,
    DiffOverlayLayer, KeybindingContext, LocalizedText, MenuTarget, PluginContext, PluginError,
    PluginManifest, PluginReadContext, PluginRegistrar, PluginSettingsScope, PluginShortcutSpec,
    SettingFieldKind, SettingFieldSpec, SettingOption, SettingsPlacement, SettingsSectionSpec,
    ShellNavigatorKey, UiItemContribution, UiSlot, ViewContribution, ViewPaneParts, ViewSlot,
    WorkbenchDiffHostKey, WorkbenchEvent, WorkbenchPlugin,
};
use githunk_plugin_review_api::{
    AsyncReviewStore, MemoryAsyncReviewStore, REVIEW_INSPECTOR_VIEW_ID, REVIEW_PLUGIN_ID,
    REVIEW_REPORT_VIEW_ID, ReviewStoreServiceKey,
};
use githunk_shell_services::{ActivityReportRendererService, ActivityReportRendererServiceKey};
use gpui_kit::assets::IconName;
use gpui_kit::{App, AppContext as _, Entity, IntoElement as _, Window, div};

/// Settings key controlling whether diff gutter review annotations are visible.
pub const SETTING_SHOW_GUTTER_ANNOTATIONS: &str = "show_gutter_annotations";
/// Settings key controlling whether submitting a branch range review updates
/// the incremental branch bookmark automatically.
pub const SETTING_AUTO_UPDATE_BOOKMARK: &str = "auto_update_bookmark";
/// Settings key configuring the default directory for direct Markdown review exports.
pub const SETTING_EXPORT_DEFAULT_DIR: &str = "export_default_dir";

pub use githunk_plugin_review_api::{
    SETTING_EXPORT_ACTIVE_CUSTOM_TEMPLATE_ID, SETTING_EXPORT_CUSTOM_COMMENT_TEMPLATE,
    SETTING_EXPORT_CUSTOM_REPORT_TEMPLATE, SETTING_EXPORT_CUSTOM_TEMPLATES,
    SETTING_EXPORT_INCLUDE_CODE_EXCERPTS, SETTING_EXPORT_INCLUDE_RESOLVED,
    SETTING_EXPORT_TEMPLATE_PRESET,
};

pub fn set_locale(locale: &str) {
    rust_i18n::set_locale(locale);
    githunk_comment_ui::set_locale(locale);
}

fn localized(key: &str) -> LocalizedText {
    LocalizedText::bilingual(
        rust_i18n::t!(key, locale = "en"),
        rust_i18n::t!(key, locale = "zh-CN"),
    )
}

/// Built-in Code Review workbench plugin.
///
/// Owns all Code Review state (`Entity<ReviewController>`), inspector UI,
/// diff/blame and branch context menu items, commands, shortcuts, settings
/// pages, template editor, multi-repo export dialog, and monthly report UI.
pub struct ReviewPlugin {
    store: Rc<dyn AsyncReviewStore>,
    active: Cell<bool>,
    controller: RefCell<Option<Entity<ReviewController>>>,
    monthly_report_renderer: Rc<monthly_report::PluginMonthlyReportRenderer>,
}

impl ReviewPlugin {
    pub fn new(store: Rc<dyn AsyncReviewStore>) -> Self {
        Self {
            store,
            active: Cell::new(false),
            controller: RefCell::new(None),
            monthly_report_renderer: Rc::new(monthly_report::PluginMonthlyReportRenderer::default()),
        }
    }

    pub fn in_memory() -> Self {
        Self::new(Rc::new(MemoryAsyncReviewStore::default()))
    }

    #[cfg(not(target_family = "wasm"))]
    pub fn with_local_dir(
        review_dir: Option<std::path::PathBuf>,
        runner: Option<githunk_backend::AsyncDeliveryRunner>,
    ) -> Self {
        let dir = review_dir.unwrap_or_else(githunk_plugin_review_api::default_reviews_dir);
        let ledger = githunk_plugin_review_api::LocalReviewStore::new(dir);
        let store: Rc<dyn AsyncReviewStore> = match runner {
            Some(runner) => Rc::new(
                githunk_plugin_review_api::LocalAsyncReviewStore::with_runner(ledger, runner),
            ),
            None => Rc::new(githunk_plugin_review_api::LocalAsyncReviewStore::new(
                ledger,
            )),
        };
        Self::new(store)
    }

    pub fn store(&self) -> Rc<dyn AsyncReviewStore> {
        Rc::clone(&self.store)
    }

    fn controller(&self) -> Option<Entity<ReviewController>> {
        self.controller.borrow().clone()
    }
}

struct ReviewCommandProvider {
    controller: Entity<ReviewController>,
}

impl CommandProvider for ReviewCommandProvider {
    fn commands(&self, _ctx: &PluginReadContext<'_>) -> Vec<CommandSpec> {
        let category = rust_i18n::t!("command.category").into_owned();
        vec![
            CommandSpec::for_marker::<ReviewAddCommentCommand>(
                category.clone(),
                rust_i18n::t!("command.add_comment").into_owned(),
                IconName::Plus,
            )
            .with_keywords(vec![
                "review".into(),
                "comment".into(),
                "annotate".into(),
                "diff".into(),
            ]),
            CommandSpec::for_marker::<ReviewStartBranchIncrementalCommand>(
                category.clone(),
                rust_i18n::t!("command.start_branch_incremental").into_owned(),
                IconName::GitBranch,
            )
            .with_keywords(vec![
                "review".into(),
                "branch".into(),
                "incremental".into(),
            ]),
            CommandSpec::for_marker::<ReviewStartBranchBaseCommand>(
                category.clone(),
                rust_i18n::t!("command.start_branch_base").into_owned(),
                IconName::GitCompare,
            )
            .with_keywords(vec!["review".into(), "branch".into(), "base".into()]),
            CommandSpec::for_marker::<ReviewClearBookmarkCommand>(
                category.clone(),
                rust_i18n::t!("command.clear_bookmark").into_owned(),
                IconName::Trash,
            )
            .with_keywords(vec!["review".into(), "bookmark".into(), "clear".into()]),
            CommandSpec::for_marker::<ReviewExportMultiRepoCommand>(
                category.clone(),
                rust_i18n::t!("command.export_multi_repo").into_owned(),
                IconName::FileText,
            )
            .with_keywords(vec!["review".into(), "export".into(), "markdown".into()]),
            CommandSpec::for_marker::<ReviewToggleAnnotationsCommand>(
                category,
                rust_i18n::t!("command.toggle_annotations").into_owned(),
                IconName::Eye,
            )
            .with_keywords(vec![
                "review".into(),
                "annotations".into(),
                "toggle".into(),
            ]),
        ]
    }

    fn execute(
        &self,
        command_id: &str,
        ctx: PluginContext,
        window: &mut Window,
        cx: &mut App,
    ) -> bool {
        match command_id {
            ReviewAddCommentCommand::ID => {
                self.controller.update(cx, |ctrl, cx| {
                    ctrl.begin_comment_for_active_file(window, cx)
                });
                true
            }
            ReviewStartBranchIncrementalCommand::ID => {
                if let Some(branch) = ctx
                    .menu_context
                    .target_branch
                    .or_else(|| ctx.active_repo.as_ref().and_then(|r| r.head_branch.clone()))
                {
                    self.controller.update(cx, |ctrl, cx| {
                        ctrl.start_branch_review(branch, BranchReviewMode::Incremental, cx);
                    });
                }
                true
            }
            ReviewStartBranchBaseCommand::ID => {
                if let Some(branch) = ctx
                    .menu_context
                    .target_branch
                    .or_else(|| ctx.active_repo.as_ref().and_then(|r| r.head_branch.clone()))
                {
                    self.controller.update(cx, |ctrl, cx| {
                        ctrl.start_branch_review(branch, BranchReviewMode::Base, cx);
                    });
                }
                true
            }
            ReviewClearBookmarkCommand::ID => {
                if let Some(branch) = ctx
                    .menu_context
                    .target_branch
                    .or_else(|| ctx.active_repo.as_ref().and_then(|r| r.head_branch.clone()))
                {
                    self.controller
                        .update(cx, |ctrl, cx| ctrl.clear_branch_bookmark(branch, cx));
                }
                true
            }
            ReviewExportMultiRepoCommand::ID => {
                let target_ws_id = ctx.menu_context.target_workspace_id;
                self.controller.update(cx, |ctrl, cx| {
                    let ws_id = target_ws_id.or_else(|| {
                        ctrl.diff_host
                            .as_ref()
                            .and_then(|host| host.active_workspace_info(cx))
                            .map(|(id, _)| id)
                    });
                    ctrl.open_multi_repo_export_dialog(ws_id, window, cx);
                });
                true
            }
            ReviewToggleAnnotationsCommand::ID => {
                self.controller
                    .update(cx, |ctrl, cx| ctrl.toggle_annotations_visible(cx));
                true
            }
            _ => false,
        }
    }
}

struct ReviewCloseGuard(Entity<ReviewController>);

impl CloseGuard for ReviewCloseGuard {
    fn check(&self, scope: &CloseGuardScope, cx: &App) -> Vec<CloseBlocker> {
        self.0.read(cx).check_close_guard(scope, cx)
    }

    fn on_discard(&self, scope: &CloseGuardScope, cx: &mut App) {
        self.0
            .update(cx, |ctrl, cx| ctrl.on_close_guard_discarded(scope, cx));
    }
}

struct ReviewCodeViewExtension {
    controller: Entity<ReviewController>,
}

impl CodeViewExtension for ReviewCodeViewExtension {
    fn diff_overlay(&self, window: &mut Window, cx: &mut App) -> Option<DiffOverlayLayer> {
        self.controller
            .update(cx, |ctrl, cx| ctrl.build_diff_overlay(window, cx))
    }

    fn context_menu_items(
        &self,
        menu: &CodeMenuContext,
        _ctx: &PluginReadContext<'_>,
    ) -> Vec<UiItemContribution> {
        if !menu.diff_selection_available || menu.diff_is_conflict {
            return Vec::new();
        }
        let can_review = matches!(
            menu.active_diff_target,
            Some(
                githunk_plugin_api::ActiveDiffTarget::Commit { .. }
                    | githunk_plugin_api::ActiveDiffTarget::CommitRange { .. }
            )
        );
        if !can_review {
            return Vec::new();
        }
        let range_label = menu.diff_selection_range_label.as_deref();
        let add_label = match range_label {
            Some(range) => rust_i18n::t!("menu.add_comment_range", range = range).into_owned(),
            None => rust_i18n::t!("menu.add_comment").into_owned(),
        };
        vec![
            UiItemContribution::new(
                ReviewAddCommentCommand::ID,
                add_label,
                IconName::MessageSquare,
            )
            .with_primary_in_code_menu(true),
        ]
    }

    fn on_diff_selection_action(
        &self,
        action_id: &str,
        anchor: &DiffAnchor,
        _code_excerpt: Option<&str>,
        _ctx: PluginContext,
        window: &mut Window,
        cx: &mut App,
    ) -> bool {
        match action_id {
            ReviewAddCommentCommand::ID => {
                self.controller.update(cx, |ctrl, cx| {
                    ctrl.begin_comment_for_anchor(anchor, window, cx)
                });
                true
            }
            _ => false,
        }
    }
}

impl WorkbenchPlugin for ReviewPlugin {
    fn id(&self) -> &'static str {
        REVIEW_PLUGIN_ID
    }

    fn display_name(&self) -> String {
        rust_i18n::t!("page.title").into_owned()
    }

    fn manifest(&self) -> PluginManifest {
        PluginManifest {
            id: REVIEW_PLUGIN_ID,
            display_name: "Code Review",
            version: env!("CARGO_PKG_VERSION"),
            dependencies: &[],
            activation: ActivationPolicy::Startup,
            toggleable: true,
        }
    }

    fn set_locale(&self, locale: &str) {
        set_locale(locale);
    }

    fn on_activate(
        &self,
        registrar: &mut ActivePluginRegistrar<'_>,
        cx: &mut App,
    ) -> Result<(), PluginError> {
        self.active.set(true);
        let diff_host = registrar.services().get::<WorkbenchDiffHostKey>();
        let nav = registrar
            .services()
            .get::<ShellNavigatorKey>()
            .map(|shared| Rc::clone(&shared.0));
        let settings = registrar.settings();
        let store = Rc::clone(&self.store);
        let ctrl = cx.new(|_| ReviewController::new(store, diff_host, settings.clone(), nav));
        *self.controller.borrow_mut() = Some(ctrl.clone());
        registrar.register_close_guard(Rc::new(ReviewCloseGuard(ctrl.clone())));
        registrar.register_code_view_extension(Rc::new(ReviewCodeViewExtension {
            controller: ctrl.clone(),
        }));

        let runtime_service = Rc::new(controller::PluginReviewRuntimeService::new(ctrl.clone()));
        registrar.provide_service::<ReviewStoreServiceKey>(Rc::clone(&self.store));
        registrar.provide_service::<ReviewRuntimeServiceKey>(
            runtime_service as Rc<dyn ReviewRuntimeService>,
        );
        self.monthly_report_renderer.configure(
            Rc::clone(&self.store),
            settings,
            registrar.services(),
            ctrl.clone(),
        );
        registrar.provide_service::<ActivityReportRendererServiceKey>(Rc::clone(
            &self.monthly_report_renderer,
        )
            as Rc<dyn ActivityReportRendererService>);
        let inspector_ctrl = ctrl.clone();
        registrar.register_view(
            ViewContribution::new(
                REVIEW_INSPECTOR_VIEW_ID,
                ViewSlot::InspectorSection,
                rust_i18n::t!("page.title").into_owned(),
                IconName::FileText,
                Rc::new(|_, _, _| div().into_any_element()),
            )
            .with_localized_title(localized("page.title"))
            .with_pane_render(Rc::new(move |_ctx, window, cx| {
                let win_id = window.window_handle().window_id();
                let expanded = !inspector_ctrl
                    .read(cx)
                    .is_panel_collapsed_for_window(Some(win_id));
                let (header, body) = inspector_ctrl
                    .update(cx, |ctrl, cx| ctrl.render_inspector_pane_parts(window, cx))?;
                Some(ViewPaneParts {
                    header,
                    body,
                    expanded,
                    min_height: 160.0,
                })
            })),
        );
        registrar.register_view(
            ViewContribution::new(
                REVIEW_REPORT_VIEW_ID,
                ViewSlot::NavigationPage,
                rust_i18n::t!("nav.report").into_owned(),
                IconName::FileText,
                Rc::new(|ctx, window, cx| {
                    ctx.services
                        .get::<githunk_shell_services::ActivityMonthlyReportHostServiceKey>()
                        .map(|host| host.render_monthly_report_page(window, cx))
                        .unwrap_or_else(|| div().into_any_element())
                }),
            )
            .with_on_activate(Rc::new(|ctx, window, cx| {
                if let Some(host) =
                    ctx.services
                        .get::<githunk_shell_services::ActivityMonthlyReportHostServiceKey>()
                {
                    host.activate_monthly_report(window, cx);
                }
            }))
            .with_header_render(Rc::new(|hoisted, ctx, window, cx| {
                ctx.services
                    .get::<githunk_shell_services::ActivityMonthlyReportHostServiceKey>()
                    .and_then(|host| host.render_monthly_report_header(hoisted, window, cx))
            }))
            .with_visibility(|ctx| {
                ctx.services
                    .has::<githunk_shell_services::ActivityMonthlyReportHostServiceKey>()
            })
            .with_localized_title(localized("nav.report"))
            .with_order(30),
        );
        registrar.register_command_provider(Rc::new(ReviewCommandProvider {
            controller: ctrl.clone(),
        }));
        registrar.register_shortcut(
            PluginShortcutSpec::for_marker::<ReviewToggleAnnotationsCommand>(
                localized("command.category"),
                localized("command.toggle_annotations"),
            )
            .with_context(KeybindingContext::ActiveRepo),
        );
        registrar.register_shortcut(
            PluginShortcutSpec::for_marker::<ReviewExportMultiRepoCommand>(
                localized("command.category"),
                localized("command.export_multi_repo"),
            )
            .with_context(KeybindingContext::Global),
        );

        Ok(())
    }

    fn on_deactivate(&self, cx: &mut App) {
        self.active.set(false);
        self.monthly_report_renderer.reset();
        if let Some(ctrl) = self.controller.borrow_mut().take() {
            ctrl.update(cx, |ctrl, cx| ctrl.clear_overlays(cx));
        }
    }

    fn on_event(&self, event: &WorkbenchEvent, _ctx: &PluginContext, cx: &mut App) {
        if !self.active.get() {
            return;
        }
        let Some(ctrl) = self.controller() else {
            return;
        };
        match event {
            WorkbenchEvent::PluginSettingChanged {
                plugin_id,
                key,
                value,
            } if plugin_id == REVIEW_PLUGIN_ID => {
                ctrl.update(cx, |ctrl, cx| ctrl.on_setting_changed(key, value, cx));
            }
            WorkbenchEvent::DiffViewCleared => {
                ctrl.update(cx, |ctrl, cx| ctrl.on_diff_view_cleared(cx));
            }
            WorkbenchEvent::RepoHistoryLoaded { tab_id } => {
                ctrl.update(cx, |ctrl, cx| ctrl.on_repo_history_loaded(*tab_id, cx));
            }
            _ => {}
        }
    }

    fn ui_items(&self, slot: UiSlot, _ctx: &PluginReadContext<'_>) -> Vec<UiItemContribution> {
        if !self.active.get() {
            return Vec::new();
        }
        match slot {
            UiSlot::ContextMenu(MenuTarget::BranchItem) => vec![
                UiItemContribution::new(
                    ReviewStartBranchIncrementalCommand::ID,
                    rust_i18n::t!("menu.branch_incremental").into_owned(),
                    IconName::MessageSquare,
                ),
                UiItemContribution::new(
                    ReviewStartBranchBaseCommand::ID,
                    rust_i18n::t!("menu.branch_compare_base").into_owned(),
                    IconName::GitBranch,
                ),
                UiItemContribution::new(
                    ReviewClearBookmarkCommand::ID,
                    rust_i18n::t!("menu.branch_clear_bookmark").into_owned(),
                    IconName::X,
                ),
            ],
            UiSlot::ContextMenu(MenuTarget::WorkspaceItem) => vec![UiItemContribution::new(
                ReviewExportMultiRepoCommand::ID,
                rust_i18n::t!("command.export_multi_repo").into_owned(),
                IconName::Download,
            )],
            _ => Vec::new(),
        }
    }

    fn on_mount(
        &self,
        registrar: &mut PluginRegistrar<'_>,
        _cx: &mut App,
    ) -> Result<(), PluginError> {
        let page_placement = SettingsPlacement::Page {
            id: REVIEW_PLUGIN_ID.to_owned(),
            title: localized("page.title"),
            description: Some(localized("page.description")),
            icon: Some(IconName::FileText),
        };

        registrar.register_settings_section(SettingsSectionSpec {
            plugin_id: REVIEW_PLUGIN_ID,
            placement: page_placement.clone(),
            order: 0,
            title: localized("settings.section_title"),
            description: Some(localized("settings.section_description")),
            fields: vec![
                SettingFieldSpec {
                    key: SETTING_SHOW_GUTTER_ANNOTATIONS.to_owned(),
                    label: localized("settings.show_gutter_annotations"),
                    description: Some(localized("settings.show_gutter_annotations_desc")),
                    kind: SettingFieldKind::Bool { default: true },
                },
                SettingFieldSpec {
                    key: SETTING_AUTO_UPDATE_BOOKMARK.to_owned(),
                    label: localized("settings.auto_update_bookmark"),
                    description: Some(localized("settings.auto_update_bookmark_desc")),
                    kind: SettingFieldKind::Bool { default: true },
                },
            ],
        });

        registrar.register_settings_section(SettingsSectionSpec {
            plugin_id: REVIEW_PLUGIN_ID,
            placement: page_placement,
            order: 1,
            title: localized("export.section_title"),
            description: Some(localized("export.section_description")),
            fields: vec![
                SettingFieldSpec {
                    key: SETTING_EXPORT_TEMPLATE_PRESET.to_owned(),
                    label: localized("export.preset"),
                    description: Some(localized("export.preset_desc")),
                    kind: SettingFieldKind::Select {
                        default: "standard".to_owned(),
                        options: vec![
                            SettingOption {
                                value: "standard".to_owned(),
                                label: localized("export.preset_standard"),
                            },
                            SettingOption {
                                value: "compact".to_owned(),
                                label: localized("export.preset_compact"),
                            },
                            SettingOption {
                                value: "ai_agent".to_owned(),
                                label: localized("export.preset_ai_agent"),
                            },
                            SettingOption {
                                value: "custom".to_owned(),
                                label: localized("export.preset_custom"),
                            },
                        ],
                    },
                },
                SettingFieldSpec {
                    key: SETTING_EXPORT_INCLUDE_RESOLVED.to_owned(),
                    label: localized("export.include_resolved"),
                    description: Some(localized("export.include_resolved_desc")),
                    kind: SettingFieldKind::Bool { default: true },
                },
                SettingFieldSpec {
                    key: SETTING_EXPORT_INCLUDE_CODE_EXCERPTS.to_owned(),
                    label: localized("export.include_code_excerpts"),
                    description: Some(localized("export.include_code_excerpts_desc")),
                    kind: SettingFieldKind::Bool { default: true },
                },
                SettingFieldSpec {
                    key: SETTING_EXPORT_DEFAULT_DIR.to_owned(),
                    label: localized("export.default_dir"),
                    description: Some(localized("export.default_dir_desc")),
                    kind: SettingFieldKind::Directory {
                        default: String::new(),
                        placeholder: Some(localized("export.default_dir_placeholder")),
                    },
                },
            ],
        });

        let settings_scope: PluginSettingsScope = registrar.settings();
        registrar.register_view(ViewContribution {
            id: "review.settings_template_header",
            plugin_id: REVIEW_PLUGIN_ID,
            slot: ViewSlot::SettingsPageHeader {
                page_id: REVIEW_PLUGIN_ID,
            },
            title: rust_i18n::t!("runtime.template_header_title").into_owned(),
            localized_title: Some(localized("runtime.template_header_title")),
            icon: IconName::FileText,
            order: 0,
            render: Rc::new(move |ctx, window, cx| {
                template_editor::render_settings_page_header(
                    settings_scope.clone(),
                    ctx,
                    window,
                    cx,
                )
            }),
            pane_render: None,
            header_render: None,
            is_visible: None,
            debug_selector: None,
            on_activate: None,
        });

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use githunk_plugin_api::{
        CloseGuardServiceKey, CodeViewExtensionServiceKey, CommandMarker, PluginHost, PluginStatus,
    };
    use githunk_plugin_review_api::{
        ReviewAuthorRef, ReviewRecord, ReviewSource, ReviewTarget, ReviewVerdict,
        SwappableAsyncReviewStore,
    };

    struct LocaleTestGuard(#[allow(dead_code)] std::sync::MutexGuard<'static, ()>);

    impl Drop for LocaleTestGuard {
        fn drop(&mut self) {
            rust_i18n::set_locale("en");
        }
    }

    fn lock_locale_for_test() -> LocaleTestGuard {
        static LOCALE_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
        LocaleTestGuard(LOCALE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner()))
    }

    #[gpui_kit::test]
    fn review_plugin_mounts_and_provides_injected_store_service(cx: &mut gpui_kit::TestAppContext) {
        let backing = Rc::new(MemoryAsyncReviewStore::default());
        let swappable = SwappableAsyncReviewStore::new(backing);
        let plugin = Rc::new(ReviewPlugin::new(Rc::new(swappable.clone())));

        let mut host = PluginHost::new();
        host.register(plugin);
        cx.update(|cx| {
            host.mount_all(cx).expect("mount review plugin");
        });

        assert_eq!(host.status(REVIEW_PLUGIN_ID), Some(&PluginStatus::Active));
        assert!(host.services().has::<ReviewStoreServiceKey>());
        assert!(host.services().has::<ReviewRuntimeServiceKey>());
        assert!(host.services().has::<ActivityReportRendererServiceKey>());
        assert_eq!(
            host.services()
                .get::<CloseGuardServiceKey>()
                .map(|g| g.len()),
            Some(1)
        );
        assert_eq!(
            host.services()
                .get::<CodeViewExtensionServiceKey>()
                .map(|r| r.len()),
            Some(1)
        );
        assert!(
            host.views_for_slot(ViewSlot::InspectorSection)
                .iter()
                .any(|v| v.id == REVIEW_INSPECTOR_VIEW_ID && v.pane_render.is_some())
        );
        assert!(
            host.views_for_slot(ViewSlot::NavigationPage)
                .iter()
                .any(|v| v.id == REVIEW_REPORT_VIEW_ID)
        );
        assert!(host.command_bus().has_provider(REVIEW_PLUGIN_ID));
        assert_eq!(host.settings_sections().len(), 2);
        assert_eq!(host.settings_sections()[0].plugin_id, REVIEW_PLUGIN_ID);
        assert_eq!(host.settings_sections()[1].plugin_id, REVIEW_PLUGIN_ID);

        let store = host
            .services()
            .get::<ReviewStoreServiceKey>()
            .expect("review store service");
        futures::executor::block_on(async {
            let record = ReviewRecord {
                id: "rev-plugin-test".to_owned(),
                source: ReviewSource::Local,
                repo_id: "repo-1".to_owned(),
                submodule_path: None,
                target: ReviewTarget::Commit {
                    oid: "0123456789abcdef0123456789abcdef01234567".to_owned(),
                },
                reviewer: ReviewAuthorRef {
                    name: "Tester".to_owned(),
                    email: "tester@example.com".to_owned(),
                },
                reviewees: Vec::new(),
                verdict: ReviewVerdict::Approved,
                summary: "Looks good".to_owned(),
                comments: Vec::new(),
                total_files: 1,
                covered_commits: 1,
                covered_insertions: 2,
                covered_deletions: 1,
                created_at: 100,
                updated_at: 100,
            };
            store.save_record(record).await.unwrap();
            assert_eq!(store.stats().await.unwrap().total_records, 1);

            swappable.replace(Rc::new(MemoryAsyncReviewStore::default()));
            assert_eq!(store.stats().await.unwrap().total_records, 0);
        });

        // Deactivating automatically reclaims inspector view, services, commands, and shortcuts.
        cx.update(|cx| {
            assert!(host.deactivate_plugin(REVIEW_PLUGIN_ID, cx));
        });
        assert_eq!(host.status(REVIEW_PLUGIN_ID), Some(&PluginStatus::Disabled));
        assert!(!host.services().has::<ReviewStoreServiceKey>());
        assert!(!host.services().has::<ReviewRuntimeServiceKey>());
        assert!(!host.services().has::<ActivityReportRendererServiceKey>());
        assert_eq!(
            host.services()
                .get::<CloseGuardServiceKey>()
                .map(|g| g.len()),
            Some(0)
        );
        assert_eq!(
            host.services()
                .get::<CodeViewExtensionServiceKey>()
                .map(|r| r.len()),
            Some(0)
        );
        assert!(host.views_for_slot(ViewSlot::InspectorSection).is_empty());
        assert!(host.views_for_slot(ViewSlot::NavigationPage).is_empty());
        assert!(!host.command_bus().has_provider(REVIEW_PLUGIN_ID));
        assert!(host.shortcuts().is_empty());

        // Re-activating restores all contributions cleanly.
        cx.update(|cx| {
            assert!(host.activate_plugin(REVIEW_PLUGIN_ID, cx).unwrap());
        });
        assert_eq!(host.status(REVIEW_PLUGIN_ID), Some(&PluginStatus::Active));
        assert!(host.services().has::<ReviewStoreServiceKey>());
        assert!(host.services().has::<ReviewRuntimeServiceKey>());
        assert!(host.services().has::<ActivityReportRendererServiceKey>());
        assert_eq!(
            host.services()
                .get::<CloseGuardServiceKey>()
                .map(|g| g.len()),
            Some(1)
        );
        assert_eq!(
            host.services()
                .get::<CodeViewExtensionServiceKey>()
                .map(|r| r.len()),
            Some(1)
        );
        assert!(
            host.views_for_slot(ViewSlot::InspectorSection)
                .iter()
                .any(|v| v.id == REVIEW_INSPECTOR_VIEW_ID && v.pane_render.is_some())
        );
        assert!(
            host.views_for_slot(ViewSlot::NavigationPage)
                .iter()
                .any(|v| v.id == REVIEW_REPORT_VIEW_ID)
        );
        assert!(host.command_bus().has_provider(REVIEW_PLUGIN_ID));
    }

    #[gpui_kit::test]
    fn review_plugin_registers_native_page_and_localized_settings(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let plugin = Rc::new(ReviewPlugin::in_memory());
        let manifest = plugin.manifest();
        assert_eq!(manifest.id, REVIEW_PLUGIN_ID);
        assert_eq!(manifest.display_name, "Code Review");
        assert!(manifest.dependencies.is_empty());

        let mut host = PluginHost::new();
        host.register(plugin);
        cx.update(|cx| {
            host.mount_all(cx).expect("mount review plugin");
        });

        let _locale_guard = lock_locale_for_test();
        host.set_locale("zh-CN");
        assert_eq!(
            host.get(REVIEW_PLUGIN_ID).unwrap().display_name(),
            "代码审查"
        );
        host.set_locale("en");
        assert_eq!(
            host.get(REVIEW_PLUGIN_ID).unwrap().display_name(),
            "Code Review"
        );

        let app_host: std::sync::Arc<dyn githunk_platform::AppHost> =
            std::sync::Arc::new(githunk_platform::NoopAppHost);
        let router: Rc<dyn githunk_backend::BackendRouter> = Rc::new(
            githunk_backend::CompositeBackendRouter::new(githunk_core::RepoOrigin::Local),
        );
        let read_ctx = PluginReadContext {
            active_repo: None,
            host: &app_host,
            router: &router,
            services: host.services().read_view(),
            settings: host.settings_store().read_view(REVIEW_PLUGIN_ID),
            menu_context: Default::default(),
        };
        let collected = host.collect_commands(&read_ctx);
        for cmd_id in [
            ReviewAddCommentCommand::ID,
            ReviewStartBranchIncrementalCommand::ID,
            ReviewStartBranchBaseCommand::ID,
            ReviewClearBookmarkCommand::ID,
            ReviewExportMultiRepoCommand::ID,
            ReviewToggleAnnotationsCommand::ID,
        ] {
            assert!(
                collected.iter().any(|c| c.id == cmd_id),
                "expected command {cmd_id} to be registered"
            );
        }

        let section = &host.settings_sections()[0];
        assert!(matches!(
            &section.placement,
            SettingsPlacement::Page { id, title, .. }
                if id == REVIEW_PLUGIN_ID
                    && title.resolve("en") == "Code Review"
                    && title.resolve("zh-CN") == "代码审查"
        ));
        assert_eq!(section.fields.len(), 2);
        assert_eq!(section.fields[0].key, SETTING_SHOW_GUTTER_ANNOTATIONS);
        assert_eq!(section.fields[1].key, SETTING_AUTO_UPDATE_BOOKMARK);
        assert!(matches!(
            section.fields[0].kind,
            SettingFieldKind::Bool { default: true }
        ));
        assert!(matches!(
            section.fields[1].kind,
            SettingFieldKind::Bool { default: true }
        ));
        let export_section = &host.settings_sections()[1];
        assert!(export_section.fields.iter().any(|f| {
            f.key == SETTING_EXPORT_DEFAULT_DIR
                && matches!(f.kind, SettingFieldKind::Directory { .. })
        }));
    }

    #[test]
    fn review_ui_helper_functions_handle_submodules_and_verdicts() {
        use std::path::{Path, PathBuf};

        assert_eq!(format_review_repo_breadcrumb("githunk", None), "githunk");
        assert_eq!(
            format_review_repo_breadcrumb("githunk", Some("  ")),
            "githunk"
        );
        assert_eq!(
            format_review_repo_breadcrumb("githunk", Some("libs/core")),
            "githunk / libs/core"
        );

        let root = Path::new("/tmp/repo");
        assert_eq!(
            join_safe_submodule_dir(root, None),
            Some(PathBuf::from("/tmp/repo"))
        );
        assert_eq!(
            join_safe_submodule_dir(root, Some("sub/mod")),
            Some(PathBuf::from("/tmp/repo/sub/mod"))
        );
        assert_eq!(join_safe_submodule_dir(root, Some("../escape")), None);
        assert_eq!(join_safe_submodule_dir(root, Some("/abs/escape")), None);

        assert_eq!(
            submodule_relative_path(root, Path::new("/tmp/repo/sub/mod"), false),
            None
        );
        assert_eq!(
            submodule_relative_path(root, Path::new("/tmp/repo/sub/mod"), true),
            Some("sub/mod".to_owned())
        );

        assert_eq!(smart_default_verdict(&[]), ReviewVerdict::Approved);
    }
}
