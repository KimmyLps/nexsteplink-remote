use crate::{
    domain::{ids::LogSetId, logs::LogSet},
    error::AppResult,
};
use async_trait::async_trait;

#[async_trait]
pub trait LogSetRepository: Send + Sync {
    async fn list(&self) -> AppResult<Vec<LogSet>>;
    async fn save(&self, set: &LogSet) -> AppResult<()>;
    async fn delete(&self, id: LogSetId) -> AppResult<()>;
}
