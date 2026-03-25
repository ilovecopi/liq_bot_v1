/// ストレージモジュール
/// リポジトリトレイトと MVP インメモリ実装

pub mod cooldown_repo;
pub mod in_memory;

use anyhow::Result;
use async_trait::async_trait;
use uuid::Uuid;

use crate::domain::{
    AptosAddress, ExecutionPlan, LiquidationCandidate, ProfitEstimate, ReserveSnapshot, TxAttempt,
};
use crate::services::cooldown::CooldownState;

/// 清算候補リポジトリ
#[async_trait]
pub trait CandidateRepository: Send + Sync {
    async fn save(&self, candidate: &LiquidationCandidate) -> Result<()>;
    async fn find_by_id(&self, id: &Uuid) -> Result<Option<LiquidationCandidate>>;
    async fn find_by_user(&self, user: &AptosAddress) -> Result<Option<LiquidationCandidate>>;
    async fn list_active(&self) -> Result<Vec<LiquidationCandidate>>;
    async fn update_status(&self, id: &Uuid, status: crate::domain::WatchStatus) -> Result<()>;
}

/// リザーブスナップショットリポジトリ
#[async_trait]
pub trait SnapshotRepository: Send + Sync {
    async fn save(&self, snapshot: &ReserveSnapshot) -> Result<()>;
    async fn find_by_asset(&self, asset: &str) -> Result<Option<ReserveSnapshot>>;
    async fn list_all(&self) -> Result<Vec<ReserveSnapshot>>;
}

/// 実行プランリポジトリ
#[async_trait]
pub trait PlanRepository: Send + Sync {
    async fn save(&self, plan: &ExecutionPlan) -> Result<()>;
    async fn find_by_id(&self, id: &Uuid) -> Result<Option<ExecutionPlan>>;
    async fn list_pending(&self) -> Result<Vec<ExecutionPlan>>;
    async fn update_status(
        &self,
        id: &Uuid,
        status: crate::domain::PlanStatus,
        hf_at_preflight: Option<rust_decimal::Decimal>,
    ) -> Result<()>;
}

/// トランザクション試行リポジトリ
#[async_trait]
pub trait AttemptRepository: Send + Sync {
    async fn save(&self, attempt: &TxAttempt) -> Result<()>;
    async fn find_by_plan(&self, plan_id: &Uuid) -> Result<Vec<TxAttempt>>;
    async fn update(&self, attempt: &TxAttempt) -> Result<()>;
}

/// クールダウンリポジトリ
#[async_trait]
pub trait CooldownRepository: Send + Sync {
    async fn save_cooldown(&self, state: &CooldownState) -> Result<()>;
    async fn get_cooldown(&self, user: &AptosAddress) -> Result<Option<CooldownState>>;
    async fn remove_cooldown(&self, user: &AptosAddress) -> Result<()>;
    async fn list_active(&self) -> Result<Vec<CooldownState>>;
}

/// 除外リストリポジトリ
#[async_trait]
pub trait ExclusionRepository: Send + Sync {
    async fn add_exclusion(&self, user: &AptosAddress, reason: &str) -> Result<()>;
    async fn is_excluded(&self, user: &AptosAddress) -> Result<bool>;
    async fn remove_exclusion(&self, user: &AptosAddress) -> Result<()>;
}

pub use cooldown_repo::InMemoryCooldownRepository;
pub use in_memory::{
    InMemoryAttemptRepository, InMemoryCandidateRepository, InMemoryPlanRepository,
    InMemorySnapshotRepository, InMemoryExclusionRepository,
};
