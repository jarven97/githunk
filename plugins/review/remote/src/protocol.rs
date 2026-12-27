use githunk_plugin_review_ledger::ReviewTarget;
use serde::{Deserialize, Serialize};

pub(crate) const REVIEW_PLUGIN_RPC_ID: &str = "review";

pub(crate) const METHOD_QUERY_RECORDS: &str = "query_records";
pub(crate) const METHOD_SAVE_RECORD: &str = "save_record";
pub(crate) const METHOD_DELETE_RECORD: &str = "delete_record";
pub(crate) const METHOD_LOAD_ALL_RECORDS: &str = "load_all_records";
pub(crate) const METHOD_FIND_LATEST_FOR_TARGET: &str = "find_latest_for_target";
pub(crate) const METHOD_LOAD_BOOKMARKS: &str = "load_bookmarks";
pub(crate) const METHOD_BOOKMARK_FOR: &str = "bookmark_for";
pub(crate) const METHOD_UPSERT_BOOKMARK: &str = "upsert_bookmark";
pub(crate) const METHOD_REMOVE_BOOKMARK: &str = "remove_bookmark";
pub(crate) const METHOD_STATS: &str = "stats";

#[derive(Serialize, Deserialize)]
pub(crate) struct DeleteRecordParams {
    pub id: String,
    pub created_at: i64,
}

#[derive(Serialize, Deserialize)]
pub(crate) struct FindLatestParams {
    pub repo_id: String,
    pub submodule_path: Option<String>,
    pub target: ReviewTarget,
}

#[derive(Serialize, Deserialize)]
pub(crate) struct BookmarkKeyParams {
    pub common_dir: String,
    pub branch_ref: String,
}
