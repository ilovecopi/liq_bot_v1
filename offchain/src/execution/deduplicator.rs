/// 重複除去
/// 同一ユーザーのプランが複数キューに入らないようにする

use dashmap::DashMap;
use uuid::Uuid;

use crate::domain::AptosAddress;

/// 重複除去マネージャー
pub struct Deduplicator {
    /// user → plan_id のマッピング
    active_plans: DashMap<AptosAddress, Uuid>,
}

impl Deduplicator {
    pub fn new() -> Self {
        Self {
            active_plans: DashMap::new(),
        }
    }

    /// ユーザーにアクティブなプランがあるか確認
    pub fn has_active_plan(&self, user: &AptosAddress) -> bool {
        self.active_plans.contains_key(user)
    }

    /// アクティブプランを登録
    pub fn register(&self, user: AptosAddress, plan_id: Uuid) {
        if let Some(old_id) = self.active_plans.insert(user.clone(), plan_id) {
            tracing::debug!(
                user = %user,
                old_plan_id = %old_id,
                new_plan_id = %plan_id,
                "プラン重複: 古いプランを上書き"
            );
        }
    }

    /// アクティブプランを解除
    pub fn unregister(&self, user: &AptosAddress) {
        if self.active_plans.remove(user).is_some() {
            tracing::debug!(user = %user, "プラン登録解除");
        }
    }

    /// ユーザーのアクティブプランIDを取得
    pub fn get_active_plan_id(&self, user: &AptosAddress) -> Option<Uuid> {
        self.active_plans.get(user).map(|v| *v)
    }

    /// アクティブプラン数を取得
    pub fn active_count(&self) -> usize {
        self.active_plans.len()
    }
}

impl Default for Deduplicator {
    fn default() -> Self {
        Self::new()
    }
}
