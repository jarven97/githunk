use std::collections::HashMap;

use gpui_kit::component::FocusableExt as _;

use super::*;

#[derive(Clone)]
pub(crate) struct AuthorFilterItem {
    pub(super) author: CommitAuthor,
}

impl SearchableListItem for AuthorFilterItem {
    type Value = String;

    fn title(&self) -> gpui_kit::SharedString {
        author_filter_label(&self.author).into()
    }

    fn matches(&self, query: &str) -> bool {
        self.author.matches_query(query)
    }

    fn render(
        &self,
        _: &mut gpui_kit::Window,
        _: &mut gpui_kit::App,
    ) -> impl gpui_kit::IntoElement {
        let label = author_filter_label(&self.author);
        div()
            .id(gpui_kit::SharedString::from(format!(
                "commit-author-option:{}",
                self.author.identity
            )))
            .aria_label(label.clone())
            .child(label)
    }

    fn value(&self) -> &Self::Value {
        &self.author.identity
    }
}

pub(crate) type AuthorFilterComboboxState = ComboboxState<SearchableVec<AuthorFilterItem>>;

pub(crate) struct AuthorFilterStore<'a> {
    pub(crate) comboboxes: &'a mut HashMap<(u64, PathBuf), Entity<AuthorFilterComboboxState>>,
    pub(crate) subscriptions: &'a mut HashMap<(u64, PathBuf), gpui_kit::Subscription>,
    pub(crate) authors: &'a mut HashMap<(u64, PathBuf), Arc<Vec<CommitAuthor>>>,
}

pub(super) fn author_filter_label(author: &CommitAuthor) -> String {
    let name = if author.name.is_empty() {
        crate::t!("graph.unknown_author").to_string()
    } else {
        author.name.clone()
    };
    if author.email.is_empty() {
        if author.commit_count == 1 {
            crate::t!("graph.author_one_commit", name = name).to_string()
        } else {
            crate::t!(
                "graph.author_commit_count",
                name = name,
                count = author.commit_count
            )
            .to_string()
        }
    } else if author.commit_count == 1 {
        crate::t!(
            "graph.author_one_commit_detail",
            name = name,
            email = author.email
        )
        .to_string()
    } else {
        crate::t!(
            "graph.author_detail",
            name = name,
            email = author.email,
            count = author.commit_count
        )
        .to_string()
    }
}

pub(crate) fn author_filter_scope_is_active(
    active_tab: Option<&Entity<RepoTab>>,
    cx: &gpui_kit::App,
    scope: &(u64, PathBuf),
) -> bool {
    active_tab.is_some_and(|tab| {
        let tab = tab.read(cx);
        tab.id == scope.0 && tab.active_worktree == scope.1
    })
}

fn author_filter_state<H: 'static>(
    store: &mut AuthorFilterStore<'_>,
    cx: &mut gpui_kit::Context<H>,
    window: &mut gpui_kit::Window,
    tab: &gpui_kit::Entity<RepoTab>,
    on_change: impl Fn(&mut H, &(u64, PathBuf), &[String], &mut gpui_kit::Context<H>) + 'static,
) -> (gpui_kit::Entity<AuthorFilterComboboxState>, (u64, PathBuf)) {
    let scope = {
        let tab = tab.read(cx);
        (tab.id, tab.active_worktree.clone())
    };
    if let Some(state) = store.comboboxes.get(&scope) {
        return (state.clone(), scope);
    }

    let authors = tab.read(cx).commit_authors();
    let items = authors
        .iter()
        .cloned()
        .map(|author| AuthorFilterItem { author })
        .collect::<Vec<_>>();
    let selected = tab.read(cx).selected_commit_author_identities();
    let indices = selected
        .iter()
        .filter_map(|identity| {
            items
                .iter()
                .position(|item| &item.author.identity == identity)
                .map(|index| IndexPath::default().row(index))
        })
        .collect::<Vec<_>>();
    let state = cx.new(|state_cx| {
        ComboboxState::new(SearchableVec::new(items), indices, window, state_cx)
            .multiple(true)
            .searchable(true)
    });
    let subscription_scope = scope.clone();
    let subscription = cx.subscribe(
        &state,
        move |host, _, event: &ComboboxEvent<SearchableVec<AuthorFilterItem>>, cx| {
            if let ComboboxEvent::Change(values) = event {
                on_change(host, &subscription_scope, values, cx);
            }
        },
    );
    store.comboboxes.insert(scope.clone(), state.clone());
    store.subscriptions.insert(scope.clone(), subscription);
    (state, scope)
}

pub(crate) fn author_filter_control<H: 'static>(
    mut store: AuthorFilterStore<'_>,
    cx: &mut gpui_kit::Context<H>,
    window: &mut gpui_kit::Window,
    tab: gpui_kit::Entity<RepoTab>,
    on_change: impl Fn(&mut H, &(u64, PathBuf), &[String], &mut gpui_kit::Context<H>) + 'static,
) -> AnyElement {
    let (state, scope) = author_filter_state(&mut store, cx, window, &tab, on_change);
    let authors = tab.read(cx).commit_authors();
    // `commit_authors` is cached per history, so pointer identity tells us
    // whether the dropdown items are stale without rebuilding a key list on
    // every frame.
    let authors_changed = store
        .authors
        .get(&scope)
        .is_none_or(|cached| !Arc::ptr_eq(cached, &authors));
    if authors_changed {
        let items = authors
            .iter()
            .cloned()
            .map(|author| AuthorFilterItem { author })
            .collect::<Vec<_>>();
        state.update(cx, |state, cx| {
            state.set_items(SearchableVec::new(items), window, cx)
        });
        store.authors.insert(scope.clone(), authors.clone());
    }
    let selected = tab.read(cx).selected_commit_author_identities();
    let current = state.read(cx).selected_values();
    if current != selected {
        state.update(cx, |state, cx| {
            state.set_selected_values(&selected, window, cx)
        });
    }
    let disabled = tab.read(cx).commit_authors().is_empty();
    let trigger_id = format!("commit-author-filter-control:{}", scope.0);
    let clear_state = state.downgrade();
    let clear_id = format!(
        "commit-author-filter-clear:{}:{}",
        scope.0,
        scope.1.display()
    );

    div()
        .w_full()
        .h_6()
        .flex()
        .items_center()
        .child(
            Combobox::new(&state)
                .xsmall()
                .appearance(false)
                .p_0()
                .border_0()
                .h_6()
                .w_full()
                .disabled(disabled)
                .menu_width(px(320.))
                .menu_max_h(px(360.))
                .search_placeholder(crate::t!("graph.filter_by_author").to_string())
                .render_trigger(move |trigger, _, cx| {
                    let colors = cx.theme().colors;
                    let active = !trigger.selection().is_empty();
                    Button::new(trigger_id.clone())
                        .dropdown_caret(true)
                        .xsmall()
                        .ghost()
                        .focus_ring(false)
                        .px_2()
                        .h_6()
                        .w_full()
                        .text_xs()
                        .font_weight(gpui_kit::FontWeight::MEDIUM)
                        .text_color(if active {
                            colors.foreground
                        } else {
                            colors.muted_foreground
                        })
                        .selected(active)
                        .label(crate::t!("graph.column_author").to_string())
                        .on_click(|_, _, _| {})
                        .into_any_element()
                })
                .footer(move |_, _| {
                    let clear_id = clear_id.clone();
                    let clear_state = clear_state.clone();
                    div()
                        .id("commit-author-filter-clear")
                        .flex()
                        .justify_center()
                        .child(
                            Button::new(clear_id)
                                .label(crate::t!("graph.clear_author_filter").to_string())
                                .xsmall()
                                .ghost()
                                .on_click(move |_, _, cx| {
                                    if let Some(state) = clear_state.upgrade() {
                                        state.update(cx, |state, cx| state.clear_selection(cx));
                                    }
                                }),
                        )
                        .into_any_element()
                }),
        )
        .into_any_element()
}
