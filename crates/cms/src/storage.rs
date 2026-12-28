use crate::{
    content::{Article, ArticleSummary},
    editorial::Metadata,
};
use anyhow::Result;

pub trait ArticleReader: Send + Sync {
    fn published_translations(&self, slug: &str) -> Result<Vec<ArticleSummary>>;
    fn find_counterpart(&self, slug: &str, language: &str) -> Result<Option<Article>>;
    fn check_readiness(&self) -> Result<()>;
    fn list_published_between(&self, start: i64, end: i64) -> Result<Vec<ArticleSummary>>;
    fn list_published(&self) -> Result<Vec<ArticleSummary>>;
    fn recent_published(&self) -> Result<Vec<ArticleSummary>>;
    fn list_published_index(
        &self,
        limit: i64,
        offset: i64,
    ) -> Result<Vec<(ArticleSummary, String)>>;
    fn search_published(&self, term: &str) -> Result<Vec<ArticleSummary>>;
    fn get_published(&self, slug: &str) -> Result<Option<Article>>;
}

/// Only valid inside a revision transaction. A stale version must fail atomically.
pub trait RevisionWriter {
    fn append_draft(
        &self,
        slug: &str,
        title: &str,
        body: &str,
        expected: i64,
        meta: &Metadata,
    ) -> Result<()>;
}

pub trait TransactionManager {
    fn with_revision_tx(
        &mut self,
        write: impl FnOnce(&dyn RevisionWriter) -> Result<()>,
    ) -> Result<()>;
}

pub struct JobClaim {
    pub id: i64,
    pub token: String,
    pub attempts: i64,
}

pub trait JobStore {
    fn claim_due(&mut self, time: i64) -> Result<Option<JobClaim>>;
    fn process_claim(&mut self, claim: JobClaim, clock: fn() -> Result<i64>) -> Result<()>;
}
