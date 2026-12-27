use super::*;

impl WorkbenchWorkspaceHost {
    pub(super) fn collect_plugin_menu_items(
        &self,
        target: crate::plugin::MenuTarget,
        cx: &App,
    ) -> Vec<githunk_plugin_api::UiItemContribution> {
        self.app
            .upgrade()
            .map(|app| app.read(cx).plugin_context_menu_items(target, cx))
            .unwrap_or_default()
    }

    pub(super) fn dispatch_branch_menu_item(
        &self,
        command_id: String,
        branch: String,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.app
            .update(cx, |app, cx| {
                app.execute_branch_plugin_command(&command_id, branch, window, cx);
            })
            .ok();
    }

    pub(super) fn dispatch_commit_menu_item(
        &self,
        command_id: String,
        author_email: String,
        author_name: String,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.app
            .update(cx, |app, cx| {
                app.execute_commit_plugin_command(
                    &command_id,
                    author_email,
                    author_name,
                    window,
                    cx,
                );
            })
            .ok();
    }
}
