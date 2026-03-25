/// インメモリリポジトリ実装（MVP用）
/// 本番環境では sqlx 等のバックエンドに差し替え可能

use anyhow::Result;
use async_trait::async_trait;
use dashmap::DashMap;
use rust_decimal::Decimal;
use uuid::Uuid;

use crate::domain::{
    AptosAddress, ExecutionPlan, LiquidationCandidate, PlanStatus, ReserveSnapshot, TxAttempt,
    WatchStatus,
};
use crate::storage::{
    AttemptRepository, CandidateRepository, ExclusionRepository, PlanRepository,
    SnapshotRepository,
};

/// インメモリ清算候補リポジトリ
pub struct InMemoryCandidateRepository {
    store: DashMap<Uuid, LiquidationCandidate>,
    /// ユーザーアドレス → candidate_id インデックス
    user_index: DashMap<AptosAddress, Uuid>,
}

impl InMemoryCandidateRepository {
    pub fn new() -> Self {
        Self {
            store: DashMap::new(),
            user_index: DashMap::new(),
        }
    }
}

impl Default for InMemoryCandidateRepository {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl CandidateRepository for InMemoryCandidateRepository {
    async fn save(&self, candidate: &LiquidationCandidate) -> Result<()> {
        self.user_index
            .insert(candidate.user.clone(), candidate.candidate_id);
        self.store.insert(candidate.candidate_id, candidate.clone());
        Ok(())
    }

    async fn find_by_id(&self, id: &Uuid) -> Result<Option<LiquidationCandidate>> {
        Ok(self.store.get(id).map(|c| c.clone()))
    }

    async fn find_by_user(&self, user: &AptosAddress) -> Result<Option<LiquidationCandidate>> {
        if let Some(id) = self.user_index.get(user) {
            return self.find_by_id(&id).await;
        }
        Ok(None)
    }

    async fn list_active(&self) -> Result<Vec<LiquidationCandidate>> {
        Ok(self
            .store
            .iter()
            .filter(|entry| {
                matches!(
                    entry.status,
                    WatchStatus::Candidate | WatchStatus::Watching
                )
            })
            .map(|entry| entry.clone())
            .collect())
    }

    async fn update_status(&self, id: &Uuid, status: WatchStatus) -> Result<()> {
        if let Some(mut entry) = self.store.get_mut(id) {
            entry.status = status;
        }
        Ok(())
    }
}

/// インメモリリザーブスナップショットリポジトリ
pub struct InMemorySnapshotRepository {
    store: DashMap<String, ReserveSnapshot>,
}

impl InMemorySnapshotRepository {
    pub fn new() -> Self {
        Self {
            store: DashMap::new(),
        }
    }
}

impl Default for InMemorySnapshotRepository {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl SnapshotRepository for InMemorySnapshotRepository {
    async fn save(&self, snapshot: &ReserveSnapshot) -> Result<()> {
        self.store
            .insert(snapshot.asset_type.clone(), snapshot.clone());
        Ok(())
    }

    async fn find_by_asset(&self, asset: &str) -> Result<Option<ReserveSnapshot>> {
        Ok(self.store.get(asset).map(|s| s.clone()))
    }

    async fn list_all(&self) -> Result<Vec<ReserveSnapshot>> {
        Ok(self.store.iter().map(|entry| entry.clone()).collect())
    }
}

/// インメモリ実行プランリポジトリ
pub struct InMemoryPlanRepository {
    store: DashMap<Uuid, ExecutionPlan>,
}

impl InMemoryPlanRepository {
    pub fn new() -> Self {
        Self {
            store: DashMap::new(),
        }
    }
}

impl Default for InMemoryPlanRepository {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl PlanRepository for InMemoryPlanRepository {
    async fn save(&self, plan: &ExecutionPlan) -> Result<()> {
        self.store.insert(plan.plan_id, plan.clone());
        Ok(())
    }

    async fn find_by_id(&self, id: &Uuid) -> Result<Option<ExecutionPlan>> {
        Ok(self.store.get(id).map(|p| p.clone()))
    }

    async fn list_pending(&self) -> Result<Vec<ExecutionPlan>> {
        Ok(self
            .store
            .iter()
            .filter(|entry| {
                matches!(
                    entry.status,
                    PlanStatus::Queued | PlanStatus::Created | PlanStatus::ReadyToSend
                )
            })
            .map(|entry| entry.clone())
            .collect())
    }

    async fn update_status(
        &self,
        id: &Uuid,
        status: PlanStatus,
        hf_at_preflight: Option<Decimal>,
    ) -> Result<()> {
        match self.store.get_mut(id) {
            Some(mut entry) => {
                entry.status = status;
                if let Some(hf) = hf_at_preflight {
                    entry.hf_at_preflight = Some(hf);
                }
                entry.updated_at = chrono::Utc::now();
                Ok(())
            }
            None => {
                tracing::warn!(plan_id = %id, "update_status: プランIDが見つかりません");
                Ok(()) // MVP: ログのみ、エラー伝播はしない
            }
        }
    }
}

/// インメモリトランザクション試行リポジトリ
pub struct InMemoryAttemptRepository {
    store: DashMap<Uuid, TxAttempt>,
    /// plan_id → attempt_ids インデックス
    plan_index: DashMap<Uuid, Vec<Uuid>>,
}

impl InMemoryAttemptRepository {
    pub fn new() -> Self {
        Self {
            store: DashMap::new(),
            plan_index: DashMap::new(),
        }
    }
}

impl Default for InMemoryAttemptRepository {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl AttemptRepository for InMemoryAttemptRepository {
    async fn save(&self, attempt: &TxAttempt) -> Result<()> {
        self.store.insert(attempt.attempt_id, attempt.clone());
        self.plan_index
            .entry(attempt.plan_id)
            .or_default()
            .push(attempt.attempt_id);
        Ok(())
    }

    async fn find_by_plan(&self, plan_id: &Uuid) -> Result<Vec<TxAttempt>> {
        if let Some(ids) = self.plan_index.get(plan_id) {
            let mut attempts: Vec<TxAttempt> = ids
                .iter()
                .filter_map(|id| self.store.get(id).map(|a| a.clone()))
                .collect();
            attempts.sort_by_key(|a| a.attempt_number);
            Ok(attempts)
        } else {
            Ok(vec![])
        }
    }

    async fn update(&self, attempt: &TxAttempt) -> Result<()> {
        self.store.insert(attempt.attempt_id, attempt.clone());
        Ok(())
    }
}

/// インメモリ除外リストリポジトリ
pub struct InMemoryExclusionRepository {
    store: DashMap<AptosAddress, String>,
}

impl InMemoryExclusionRepository {
    pub fn new() -> Self {
        Self {
            store: DashMap::new(),
        }
    }
}

impl Default for InMemoryExclusionRepository {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl ExclusionRepository for InMemoryExclusionRepository {
    async fn add_exclusion(&self, user: &AptosAddress, reason: &str) -> Result<()> {
        self.store.insert(user.clone(), reason.to_string());
        Ok(())
    }

    async fn is_excluded(&self, user: &AptosAddress) -> Result<bool> {
        Ok(self.store.contains_key(user))
    }

    async fn remove_exclusion(&self, user: &AptosAddress) -> Result<()> {
        self.store.remove(user);
        Ok(())
    }
}
