use std::collections::BTreeMap;

use githunk_plugin_api::{CommandSpec, PluginReadContext};
use githunk_plugin_forge_api::ForgeRegistry;
use gpui_kit::assets::IconName as AssetIconName;
use rust_i18n::t;

use crate::{
    ForgeAuthCommand, ForgeIssuesCommand, ForgeOpenGitHubRepoCommand, ForgeOpenGitLabRepoCommand,
    ForgePullRequestsCommand, GITHUB_ICON_PATH, GITLAB_ICON_PATH, load_forge_config,
    sync_custom_hosts_from_config,
};

pub(crate) fn has_active_forge_target(
    registry: &ForgeRegistry,
    ssh_aliases: &BTreeMap<String, String>,
    ctx: &PluginReadContext<'_>,
) -> bool {
    let config = load_forge_config(&ctx.settings);
    sync_custom_hosts_from_config(registry, &config);
    let Some(repo) = ctx.active_repo.as_ref() else {
        return false;
    };
    registry
        .resolve_remotes_with_ssh_aliases(
            repo.remotes.iter().map(|(n, u)| (n.as_str(), u.as_str())),
            ssh_aliases,
        )
        .is_some()
}

pub(crate) fn build_forge_commands(
    registry: &ForgeRegistry,
    ssh_aliases: &BTreeMap<String, String>,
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
    let active_target = ctx.active_repo.as_ref().and_then(|repo| {
        registry
            .resolve_remotes_with_ssh_aliases(
                repo.remotes.iter().map(|(n, u)| (n.as_str(), u.as_str())),
                ssh_aliases,
            )
            .map(|(provider, repo, _)| (provider, repo))
    });
    let has_target = active_target.is_some();
    let detail_auth = (!provider_names.is_empty()).then(|| provider_names.join(" / "));
    let target_detail = active_target.as_ref().map(|(_, repo)| repo.full_name());

    let category = t!("forge.category").to_string();
    let mut cmds = vec![
        CommandSpec::for_marker::<ForgeAuthCommand>(
            category.clone(),
            t!("forge.cmd.auth").to_string(),
            AssetIconName::Globe,
        )
        .with_detail(detail_auth)
        .with_keywords(vec![
            "forge".into(),
            "github".into(),
            "gitlab".into(),
            "oauth".into(),
            "login".into(),
            "auth".into(),
            "token".into(),
            "授权".into(),
            "登录".into(),
            "账号".into(),
            "代码托管".into(),
        ]),
    ];

    if registry.provider("github").is_some() {
        cmds.push(
            CommandSpec::for_marker::<ForgeOpenGitHubRepoCommand>(
                category.clone(),
                t!("forge.cmd.open_github_repo").to_string(),
                AssetIconName::GitBranch,
            )
            .with_icon_path(GITHUB_ICON_PATH)
            .with_detail(Some("GitHub".to_owned()))
            .with_keywords(vec![
                "forge".into(),
                "github".into(),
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
            ]),
        );
    }

    if registry.provider("gitlab").is_some() {
        cmds.push(
            CommandSpec::for_marker::<ForgeOpenGitLabRepoCommand>(
                category.clone(),
                t!("forge.cmd.open_gitlab_repo").to_string(),
                AssetIconName::GitBranch,
            )
            .with_icon_path(GITLAB_ICON_PATH)
            .with_detail(Some("GitLab".to_owned()))
            .with_keywords(vec![
                "forge".into(),
                "gitlab".into(),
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
            ]),
        );
    }

    cmds.push(
        CommandSpec::for_marker::<ForgePullRequestsCommand>(
            category.clone(),
            t!("forge.cmd.pull_requests").to_string(),
            AssetIconName::GitMerge,
        )
        .with_detail(target_detail.clone())
        .with_disabled(!has_target)
        .with_keywords(vec![
            "forge".into(),
            "github".into(),
            "gitlab".into(),
            "pr".into(),
            "mr".into(),
            "pull".into(),
            "merge".into(),
            "request".into(),
            "review".into(),
            "拉取请求".into(),
            "合并请求".into(),
        ]),
    );

    cmds.push(
        CommandSpec::for_marker::<ForgeIssuesCommand>(
            category,
            t!("forge.cmd.issues").to_string(),
            AssetIconName::MessageSquare,
        )
        .with_detail(target_detail)
        .with_disabled(!has_target)
        .with_keywords(vec![
            "forge".into(),
            "github".into(),
            "gitlab".into(),
            "issue".into(),
            "issues".into(),
            "bug".into(),
            "ticket".into(),
            "问题".into(),
            "议题".into(),
        ]),
    );

    cmds
}
