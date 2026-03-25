/// 優先度付きキュー抽象
/// 実行プランを優先度順に処理する

use anyhow::Result;
use rust_decimal::Decimal;
use std::cmp::Ordering;
use std::collections::BinaryHeap;
use tokio::sync::Mutex;
use uuid::Uuid;

use crate::domain::ExecutionPlan;

/// キューアイテム（優先度込み）
#[derive(Debug, Clone)]
struct QueueItem {
    priority: Decimal,
    plan_id: Uuid,
    plan: ExecutionPlan,
    enqueued_at: chrono::DateTime<chrono::Utc>,
}

impl PartialEq for QueueItem {
    fn eq(&self, other: &Self) -> bool {
        self.plan_id == other.plan_id
    }
}

impl Eq for QueueItem {}

impl PartialOrd for QueueItem {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for QueueItem {
    fn cmp(&self, other: &Self) -> Ordering {
        // 高いスコアが先（BinaryHeap は最大ヒープ）
        self.priority
            .partial_cmp(&other.priority)
            .unwrap_or(Ordering::Equal)
    }
}

/// 優先度付きキュー
pub struct PriorityQueue {
    inner: Mutex<BinaryHeap<QueueItem>>,
    max_size: usize,
}

impl PriorityQueue {
    pub fn new(max_size: usize) -> Self {
        Self {
            inner: Mutex::new(BinaryHeap::new()),
            max_size,
        }
    }

    /// プランをエンキュー
    pub async fn enqueue(&self, plan: ExecutionPlan) -> Result<()> {
        let mut queue = self.inner.lock().await;

        if queue.len() >= self.max_size {
            anyhow::bail!(
                "キューが満杯 ({}/{})",
                queue.len(),
                self.max_size
            );
        }

        let item = QueueItem {
            priority: plan.priority_score,
            plan_id: plan.plan_id,
            enqueued_at: chrono::Utc::now(),
            plan,
        };

        tracing::debug!(
            plan_id = %item.plan_id,
            priority = %item.priority,
            queue_size = queue.len() + 1,
            "プランをキューに追加"
        );

        queue.push(item);
        Ok(())
    }

    /// 最高優先度のプランをデキュー
    pub async fn dequeue(&self) -> Option<(ExecutionPlan, u64)> {
        let mut queue = self.inner.lock().await;
        queue.pop().map(|item| {
            let wait_secs = (chrono::Utc::now() - item.enqueued_at).num_seconds() as u64;
            tracing::debug!(
                plan_id = %item.plan_id,
                priority = %item.priority,
                wait_secs = wait_secs,
                "プランをキューから取り出し"
            );
            (item.plan, wait_secs)
        })
    }

    /// キューサイズを取得
    pub async fn len(&self) -> usize {
        self.inner.lock().await.len()
    }

    /// キューが空か
    pub async fn is_empty(&self) -> bool {
        self.inner.lock().await.is_empty()
    }

    /// 特定プランIDをキューから削除（重複除去用）
    pub async fn remove(&self, plan_id: &Uuid) -> bool {
        let mut queue = self.inner.lock().await;
        let before = queue.len();
        // BinaryHeap には直接 remove がないので再構築
        let items: Vec<QueueItem> = queue.drain().filter(|i| &i.plan_id != plan_id).collect();
        *queue = items.into_iter().collect();
        queue.len() < before
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::{FlashLoanDecision, PlanStatus, ProfitEstimate, WatchStatus};
    use chrono::Utc;
    use rust_decimal_macros::dec;

    fn make_plan(priority: Decimal) -> ExecutionPlan {
        ExecutionPlan {
            plan_id: Uuid::new_v4(),
            candidate_id: Uuid::new_v4(),
            user: "0xtest".to_string(),
            debt_asset: "USDC".to_string(),
            collateral_asset: "APT".to_string(),
            repay_amount_raw: 1000000,
            flash_loan: FlashLoanDecision::OwnFunds,
            profit_estimate: ProfitEstimate {
                estimate_id: Uuid::new_v4(),
                candidate_id: Uuid::new_v4(),
                collateral_asset: "APT".to_string(),
                debt_asset: "USDC".to_string(),
                repay_amount: dec!(100),
                collateral_received: dec!(105),
                collateral_received_usd: dec!(105),
                repay_cost_usd: dec!(100),
                bonus_usd: dec!(5),
                gas_cost_usd: dec!(1),
                flash_loan_fee_usd: dec!(0),
                slippage_cost_usd: dec!(0.5),
                swap_cost_usd: dec!(0.2625),
                net_profit_usd: dec!(3.2375),
                estimated_at: Utc::now(),
            },
            status: PlanStatus::Created,
            hf_at_detection: dec!(0.95),
            hf_at_preflight: None,
            created_at: Utc::now(),
            updated_at: Utc::now(),
            priority_score: priority,
            dex_id: 1u8,
            swap_params: b"{}".to_vec(),
            min_out: 99_000_000,
            min_profit_usd: dec!(1.0),
            min_profit_raw: 1_000_000,
            deadline: (Utc::now().timestamp() as u64) + 60,
        }
    }

    #[tokio::test]
    async fn 優先度が高いプランが先にデキューされる() {
        let queue = PriorityQueue::new(10);

        let low_plan = make_plan(dec!(1));
        let high_plan = make_plan(dec!(100));
        let mid_plan = make_plan(dec!(50));

        queue.enqueue(low_plan.clone()).await.unwrap();
        queue.enqueue(high_plan.clone()).await.unwrap();
        queue.enqueue(mid_plan.clone()).await.unwrap();

        let (first, _) = queue.dequeue().await.unwrap();
        assert_eq!(first.priority_score, dec!(100));

        let (second, _) = queue.dequeue().await.unwrap();
        assert_eq!(second.priority_score, dec!(50));
    }
}
