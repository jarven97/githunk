use githunk_plugin_api::{CommandSpec, PluginReadContext};
use githunk_plugin_forge_api::ForgeRegistry;
use gpui_kit::assets::IconName as AssetIconName;
use rust_i18n::t;

use crate::{
    ForgeAuthCommand, ForgeIssuesCommand, ForgePullRequestsCommand, load_forge_config,
    open_repo_command_id, sync_custom_hosts_from_config,
};

pub(crate) fn has_active_forge_target(
    registry: &ForgeRegistry,
    ctx: &PluginReadContext<'_>,
) -> bool {
    let config = load_forge_config(&ctx.settings);
    sync_custom_hosts_from_config(registry, &config);
    let Some(repo) = ctx.active_repo.as_ref() else {
        return false;
    };
    registry
        .resolve_remotes(repo.remotes.iter().map(|(n, u)| (n.as_str(), u.as_str())))
        .is_some()
}

pub(crate) fn build_forge_commands(
    registry: &ForgeRegistry,
    ctx: &PluginReadContext<'_>,
) -> Vec<CommandSpec> {
    if registry.is_empty() {
        return Vec::new();
    }
    let provider_names: Vec<String> = registry
        .providers()
        .iter()
        .map(|p| p.display_name().to_owned())
        .collect();
    let provider_ids: Vec<String> = registry
        .providers()
        .iter()
        .map(|p| p.id().to_owned())
        .collect();
    let active_target = ctx.active_repo.as_ref().and_then(|repo| {
        registry.resolve_remotes(repo.remotes.iter().map(|(n, u)| (n.as_str(), u.as_str())))
    });
    let has_target = active_target.is_some();
    let detail_auth = (!provider_names.is_empty()).then(|| provider_names.join(" / "));
    let target_detail = active_target.as_ref().map(|(_, repo)| repo.full_name());

    let category = t!("forge.category").to_string();
    let mut auth_keywords = vec![
        "forge".into(),
        "oauth".into(),
        "login".into(),
        "auth".into(),
        "token".into(),
        "授权".into(),
        "登录".into(),
        "账号".into(),
        "代码托管".into(),
    ];
    auth_keywords.extend(provider_ids.iter().cloned());

    let mut cmds = vec![
        CommandSpec::for_marker::<ForgeAuthCommand>(
            category.clone(),
            t!("forge.cmd.auth").to_string(),
            AssetIconName::Globe,
        )
        .with_detail(detail_auth)
        .with_keywords(auth_keywords),
    ];

    for provider in registry.providers() {
        let display_name = provider.display_name();
        let mut spec = CommandSpec::dynamic(
            open_repo_command_id(provider.id()),
            category.clone(),
            t!("forge.cmd.open_provider_repo", provider = display_name).to_string(),
            AssetIconName::GitBranch,
        )
        .with_detail(Some(display_name.to_owned()))
        .with_keywords(vec![
            "forge".into(),
            provider.id().to_owned(),
            display_name.to_ascii_lowercase(),
            "remote".into(),
            "open".into(),
            "connect".into(),
            "virtual".into(),
            "vfs".into(),
            "远程".into(),
            "打开".into(),
            "连接".into(),
            "免克隆".into(),
            "仓库".into(),
        ]);
        if let Some(icon_path) = provider.icon_path() {
            spec = spec.with_icon_path(icon_path);
        }
        cmds.push(spec);
    }

    let mut pr_keywords = vec![
        "forge".into(),
        "pr".into(),
        "mr".into(),
        "pull".into(),
        "merge".into(),
        "request".into(),
        "review".into(),
        "拉取请求".into(),
        "合并请求".into(),
    ];
    pr_keywords.extend(provider_ids.iter().cloned());

    cmds.push(
        CommandSpec::for_marker::<ForgePullRequestsCommand>(
            category.clone(),
            t!("forge.cmd.pull_requests").to_string(),
            AssetIconName::GitMerge,
        )
        .with_detail(target_detail.clone())
        .with_disabled(!has_target)
        .with_keywords(pr_keywords),
    );

    let mut issue_keywords = vec![
        "forge".into(),
        "issue".into(),
        "issues".into(),
        "bug".into(),
        "ticket".into(),
        "问题".into(),
        "议题".into(),
    ];
    issue_keywords.extend(provider_ids);

    cmds.push(
        CommandSpec::for_marker::<ForgeIssuesCommand>(
            category,
            t!("forge.cmd.issues").to_string(),
            AssetIconName::MessageSquare,
        )
        .with_detail(target_detail)
        .with_disabled(!has_target)
        .with_keywords(issue_keywords),
    );

    cmds
}
