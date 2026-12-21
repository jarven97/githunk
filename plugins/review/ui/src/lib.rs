rust_i18n::i18n!("locales", fallback = "en");

use std::rc::Rc;

use githunk_plugin_api::{
    ActivationPolicy, ActivePluginRegistrar, CommandSpec, KeybindingContext, LocalizedText,
    PluginError, PluginManifest, PluginRegistrar, PluginShortcutSpec, SettingFieldKind,
    SettingFieldSpec, SettingOption, SettingsPlacement, SettingsSectionSpec, WorkbenchPlugin,
};
use githunk_plugin_review_api::{
    AsyncReviewStore, MemoryAsyncReviewStore, REVIEW_PLUGIN_ID, ReviewAddCommentCommand,
    ReviewClearBookmarkCommand, ReviewExportMultiRepoCommand, ReviewStartBranchBaseCommand,
    ReviewStartBranchIncrementalCommand, ReviewStoreServiceKey, ReviewToggleAnnotationsCommand,
};
use gpui_kit::App;
use gpui_kit::assets::IconName;

/// Settings key controlling whether diff gutter review annotations are visible.
pub const SETTING_SHOW_GUTTER_ANNOTATIONS: &str = "show_gutter_annotations";
/// Settings key controlling whether submitting a branch range review updates
/// the incremental branch bookmark automatically.
pub const SETTING_AUTO_UPDATE_BOOKMARK: &str = "auto_update_bookmark";

pub use githunk_plugin_review_api::{
    SETTING_EXPORT_CUSTOM_COMMENT_TEMPLATE, SETTING_EXPORT_CUSTOM_REPORT_TEMPLATE,
    SETTING_EXPORT_INCLUDE_CODE_EXCERPTS, SETTING_EXPORT_INCLUDE_RESOLVED,
    SETTING_EXPORT_TEMPLATE_PRESET, markdown_export_options_from_settings,
};

pub fn set_locale(locale: &str) {
    rust_i18n::set_locale(locale);
}

fn localized(key: &str) -> LocalizedText {
    LocalizedText::bilingual(
        rust_i18n::t!(key, locale = "en"),
        rust_i18n::t!(key, locale = "zh-CN"),
    )
}

/// Built-in Code Review workbench plugin.
///
/// The backing [`AsyncReviewStore`] is injected by the host composition root
/// (`apps/desktop` or `apps/web`) rather than pulled from `AppHost`, keeping
/// storage lifecycle decoupled from platform primitives.
pub struct ReviewPlugin {
    store: Rc<dyn AsyncReviewStore>,
}

impl ReviewPlugin {
    pub fn new(store: Rc<dyn AsyncReviewStore>) -> Self {
        Self { store }
    }

    pub fn in_memory() -> Self {
        Self::new(Rc::new(MemoryAsyncReviewStore::default()))
    }

    pub fn store(&self) -> Rc<dyn AsyncReviewStore> {
        Rc::clone(&self.store)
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
        _cx: &mut App,
    ) -> Result<(), PluginError> {
        registrar.provide_service::<ReviewStoreServiceKey>(Rc::clone(&self.store));

        registrar.register_command(
            CommandSpec::for_marker::<ReviewAddCommentCommand>(
                "Review",
                "Add Review Comment",
                IconName::Plus,
            )
            .with_keywords(vec![
                "review".into(),
                "comment".into(),
                "annotate".into(),
                "diff".into(),
            ]),
        );
        registrar.register_command(
            CommandSpec::for_marker::<ReviewStartBranchIncrementalCommand>(
                "Review",
                "Review Unreviewed Branch Changes",
                IconName::GitBranch,
            )
            .with_keywords(vec![
                "review".into(),
                "branch".into(),
                "incremental".into(),
            ]),
        );
        registrar.register_command(
            CommandSpec::for_marker::<ReviewStartBranchBaseCommand>(
                "Review",
                "Review Branch Against Base",
                IconName::GitCompare,
            )
            .with_keywords(vec!["review".into(), "branch".into(), "base".into()]),
        );
        registrar.register_command(
            CommandSpec::for_marker::<ReviewClearBookmarkCommand>(
                "Review",
                "Clear Branch Review Bookmark",
                IconName::Trash,
            )
            .with_keywords(vec!["review".into(), "bookmark".into(), "clear".into()]),
        );
        registrar.register_command(
            CommandSpec::for_marker::<ReviewExportMultiRepoCommand>(
                "Review",
                "Export Multi-Repo Review Markdown",
                IconName::FileText,
            )
            .with_keywords(vec!["review".into(), "export".into(), "markdown".into()]),
        );
        registrar.register_command(
            CommandSpec::for_marker::<ReviewToggleAnnotationsCommand>(
                "Review",
                "Toggle Review Gutter Annotations",
                IconName::Eye,
            )
            .with_keywords(vec![
                "review".into(),
                "annotations".into(),
                "toggle".into(),
            ]),
        );

        registrar.register_shortcut(
            PluginShortcutSpec::for_marker::<ReviewToggleAnnotationsCommand>(
                REVIEW_PLUGIN_ID,
                localized("command.category"),
                localized("command.toggle_annotations"),
            )
            .with_context(KeybindingContext::ActiveRepo),
        );
        registrar.register_shortcut(
            PluginShortcutSpec::for_marker::<ReviewExportMultiRepoCommand>(
                REVIEW_PLUGIN_ID,
                localized("command.category"),
                localized("command.export_multi_repo"),
            )
            .with_context(KeybindingContext::Global),
        );

        Ok(())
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
                    key: SETTING_EXPORT_CUSTOM_REPORT_TEMPLATE.to_owned(),
                    label: localized("export.custom_report_template"),
                    description: Some(localized("export.custom_report_template_desc")),
                    kind: SettingFieldKind::TextArea {
                        default: githunk_plugin_review_api::DEFAULT_CUSTOM_REPORT_TEMPLATE
                            .to_owned(),
                        placeholder: None,
                        rows: 8,
                    },
                },
                SettingFieldSpec {
                    key: SETTING_EXPORT_CUSTOM_COMMENT_TEMPLATE.to_owned(),
                    label: localized("export.custom_comment_template"),
                    description: Some(localized("export.custom_comment_template_desc")),
                    kind: SettingFieldKind::TextArea {
                        default: githunk_plugin_review_api::DEFAULT_CUSTOM_COMMENT_TEMPLATE
                            .to_owned(),
                        placeholder: None,
                        rows: 6,
                    },
                },
            ],
        });

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use githunk_plugin_api::{CommandMarker, PluginHost, PluginStatus};
    use githunk_plugin_review_api::{
        ReviewAuthorRef, ReviewRecord, ReviewSource, ReviewTarget, ReviewVerdict,
        SwappableAsyncReviewStore,
    };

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
        assert!(
            host.command_bus()
                .get(ReviewAddCommentCommand::ID)
                .is_some()
        );
        assert!(
            host.command_bus()
                .get(ReviewExportMultiRepoCommand::ID)
                .is_some()
        );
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

            // Swapping the backing store is immediately visible through the service key.
            swappable.replace(Rc::new(MemoryAsyncReviewStore::default()));
            assert_eq!(store.stats().await.unwrap().total_records, 0);
        });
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

        for cmd_id in [
            ReviewAddCommentCommand::ID,
            ReviewStartBranchIncrementalCommand::ID,
            ReviewStartBranchBaseCommand::ID,
            ReviewClearBookmarkCommand::ID,
            ReviewExportMultiRepoCommand::ID,
            ReviewToggleAnnotationsCommand::ID,
        ] {
            assert!(
                host.command_bus().get(cmd_id).is_some(),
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
    }
}
