/// クォート再検証サービス
/// 送信直前に最新オラクル価格でプランの収益性・スワップ出力・期限を最終確認する
///
/// 呼び出しタイミング: Orchestrator がプランを送信する直前（preflight HF 検証の後）
///
/// 検証内容:
///   1. deadline_ts: プランが期限切れでないか
///   2. OutputBelowMinOut: 現在価格でのスワップ出力が flash loan 返済に足りるか
///   3. ProfitBelowMinProfit: 現在価格での純利益が min_profit を上回るか

use anyhow::Result;
use chrono::Utc;
use rust_decimal::Decimal;
use std::sync::Arc;

use crate::adapters::oracle::OraclePort;
use crate::domain::{ExecutionPlan, QuoteRevalidationFailure};

/// クォート再検証の結果
#[derive(Debug)]
pub enum QuoteRevalidationResult {
    /// 全チェック通過 → 送信可能
    Valid,
    /// いずれかのチェック失敗 → 送信中止
    Invalid { reason: QuoteRevalidationFailure },
}

/// クォート再検証サービス
pub struct QuoteRevalidationService {
    oracle: Arc<dyn OraclePort>,
}

impl QuoteRevalidationService {
    pub fn new(oracle: Arc<dyn OraclePort>) -> Self {
        Self { oracle }
    }

    /// プランのクォートを再検証する
    ///
    /// # 検証ロジック
    ///
    /// 現在のオラクル価格を取得し、以下を確認する:
    ///   1. 期限切れチェック (`now > deadline_ts`)
    ///   2. 出力充足チェック: 現在担保受取USD ≥ flash loan 返済必要 USD
    ///   3. 利益チェック: 現在推定純利益 ≥ min_profit
    ///
    /// NOTE: min_out は raw 単位のためオフチェーン検証では USD ベースの近似チェックを使用する。
    ///       オンチェーン実行時はスマートコントラクトが min_out を直接検証する。
    pub async fn revalidate(&self, plan: &ExecutionPlan) -> Result<QuoteRevalidationResult> {
        // 1. 期限チェック（オラクル呼び出し前に実行: 高速パス）
        // deadline は u64 秒（オンチェーン deadline: u64 と同一セマンティクス）
        let now_ts = Utc::now().timestamp();
        let deadline_ts = plan.deadline as i64;
        if now_ts > deadline_ts {
            tracing::warn!(
                plan_id = %plan.plan_id,
                user = %plan.user,
                deadline = plan.deadline,
                now_ts = now_ts,
                "クォート再検証失敗: 期限切れ"
            );
            return Ok(QuoteRevalidationResult::Invalid {
                reason: QuoteRevalidationFailure::DeadlineExpired {
                    deadline_ts,
                    now_ts,
                },
            });
        }

        // 2. 現在価格取得
        let collateral_price = match self.oracle.get_price(&plan.collateral_asset).await {
            Ok(p) => p,
            Err(e) => {
                tracing::warn!(
                    plan_id = %plan.plan_id,
                    asset = %plan.collateral_asset,
                    error = %e,
                    "クォート再検証: 担保アセット価格取得失敗"
                );
                return Ok(QuoteRevalidationResult::Invalid {
                    reason: QuoteRevalidationFailure::QuoteFetchFailed {
                        detail: format!("担保アセット価格取得失敗: {}", e),
                    },
                });
            }
        };

        let debt_price = match self.oracle.get_price(&plan.debt_asset).await {
            Ok(p) => p,
            Err(e) => {
                tracing::warn!(
                    plan_id = %plan.plan_id,
                    asset = %plan.debt_asset,
                    error = %e,
                    "クォート再検証: デットアセット価格取得失敗"
                );
                return Ok(QuoteRevalidationResult::Invalid {
                    reason: QuoteRevalidationFailure::QuoteFetchFailed {
                        detail: format!("デットアセット価格取得失敗: {}", e),
                    },
                });
            }
        };

        // 3. 現在価格での担保受取 USD 再計算
        // collateral_received はプラン生成時の担保量（担保単位）
        let current_collateral_received_usd =
            plan.profit_estimate.collateral_received * collateral_price.price_usd;

        // 現在価格での返済コスト USD 再計算
        // repay_amount はプラン生成時の返済量（デット単位）
        let current_repay_cost_usd =
            plan.profit_estimate.repay_amount * debt_price.price_usd;

        // 4. 出力充足チェック
        // flash loan 返済 + プレミアムに必要な最低 USD を現在価格で確認
        let required_repay_usd = current_repay_cost_usd + plan.profit_estimate.flash_loan_fee_usd;
        if current_collateral_received_usd < required_repay_usd {
            tracing::warn!(
                plan_id = %plan.plan_id,
                user = %plan.user,
                current_collateral_usd = %current_collateral_received_usd,
                required_repay_usd = %required_repay_usd,
                collateral_price = %collateral_price.price_usd,
                debt_price = %debt_price.price_usd,
                "クォート再検証失敗: 出力不足（flash loan 返済に足りない）"
            );
            return Ok(QuoteRevalidationResult::Invalid {
                reason: QuoteRevalidationFailure::OutputBelowMinOut {
                    current_collateral_usd: current_collateral_received_usd.to_string(),
                    required_repay_usd: required_repay_usd.to_string(),
                },
            });
        }

        // 5. 純利益チェック
        // 現在価格での粗利を計算し、固定コストを差し引く
        // 固定コスト（スリッページ・スワップ手数料・ガス）はプラン生成時の値を使用（保守的）
        let current_gross = current_collateral_received_usd - current_repay_cost_usd;
        let fixed_costs = plan.profit_estimate.slippage_cost_usd
            + plan.profit_estimate.swap_cost_usd
            + plan.profit_estimate.gas_cost_usd;
        let current_net_profit = current_gross - plan.profit_estimate.flash_loan_fee_usd - fixed_costs;

        if current_net_profit < plan.min_profit_usd {
            tracing::warn!(
                plan_id = %plan.plan_id,
                user = %plan.user,
                current_net_profit = %current_net_profit,
                min_profit_usd = %plan.min_profit_usd,
                min_profit_raw = plan.min_profit_raw,
                collateral_price = %collateral_price.price_usd,
                debt_price = %debt_price.price_usd,
                "クォート再検証失敗: 純利益が最低閾値を下回る"
            );
            return Ok(QuoteRevalidationResult::Invalid {
                reason: QuoteRevalidationFailure::ProfitBelowMinProfit {
                    current_profit_usd: current_net_profit.to_string(),
                    min_profit_usd: plan.min_profit_usd.to_string(),
                },
            });
        }

        tracing::info!(
            plan_id = %plan.plan_id,
            user = %plan.user,
            current_net_profit = %current_net_profit,
            min_profit_usd = %plan.min_profit_usd,
            deadline = plan.deadline,
            now_ts = now_ts,
            "クォート再検証通過"
        );

        Ok(QuoteRevalidationResult::Valid)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapters::oracle::MockOracleAdapter;
    use crate::domain::{FlashLoanDecision, PlanStatus, ProfitEstimate};
    use chrono::Utc;
    use rust_decimal_macros::dec;
    use uuid::Uuid;

    fn make_test_plan(
        net_profit: rust_decimal::Decimal,
        min_profit_usd: rust_decimal::Decimal,
        deadline: u64,
    ) -> ExecutionPlan {
        ExecutionPlan {
            plan_id: Uuid::new_v4(),
            candidate_id: Uuid::new_v4(),
            user: "0xtest".to_string(),
            debt_asset: "USDC".to_string(),
            collateral_asset: "APT".to_string(),
            repay_amount_raw: 50_000_000,
            flash_loan: FlashLoanDecision::OwnFunds,
            profit_estimate: ProfitEstimate {
                estimate_id: Uuid::new_v4(),
                candidate_id: Uuid::new_v4(),
                collateral_asset: "APT".to_string(),
                debt_asset: "USDC".to_string(),
                repay_amount: dec!(50),          // 50 USDC
                collateral_received: dec!(5.25), // 5.25 APT (bonus込み)
                collateral_received_usd: dec!(52.5),
                repay_cost_usd: dec!(50),
                bonus_usd: dec!(2.5),
                gas_cost_usd: dec!(1.2),
                flash_loan_fee_usd: dec!(0),
                slippage_cost_usd: dec!(0.2625),
                swap_cost_usd: dec!(0.13125),
                net_profit_usd: net_profit,
                estimated_at: Utc::now(),
            },
            status: PlanStatus::Created,
            hf_at_detection: dec!(0.95),
            hf_at_preflight: None,
            created_at: Utc::now(),
            updated_at: Utc::now(),
            priority_score: dec!(5),
            dex_id: 1u8,
            swap_params: b"{}".to_vec(),
            min_out: 49_000_000,
            min_profit_usd,
            min_profit_raw: 100_000, // 0.1 USDC (6 decimals)
            deadline,
        }
    }

    #[tokio::test]
    async fn 期限切れプランが拒否される() {
        let oracle = Arc::new(MockOracleAdapter::new());
        let service = QuoteRevalidationService::new(oracle);

        // 10秒前に期限切れ（u64 なので underflow しないよう saturating_sub）
        let past_deadline = (Utc::now().timestamp() as u64).saturating_sub(10);
        let plan = make_test_plan(dec!(0.9), dec!(0.1), past_deadline);

        let result = service.revalidate(&plan).await.unwrap();
        assert!(matches!(
            result,
            QuoteRevalidationResult::Invalid {
                reason: QuoteRevalidationFailure::DeadlineExpired { .. }
            }
        ));
    }

    #[tokio::test]
    async fn 利益不足で拒否される() {
        // APT @ $10（変化なし）、USDC @ $1
        // 担保受取 $52.5 > 返済必要 $50 → 出力チェックは通過
        // current_gross = $2.5、fixed_costs ≈ $1.59、current_net ≈ $0.91 < min_profit $5.0 → 利益不足
        let oracle = Arc::new(
            MockOracleAdapter::new()
                .with_price("APT".to_string(), dec!(10.0))
                .with_price("USDC".to_string(), dec!(1.0)),
        );
        let service = QuoteRevalidationService::new(oracle);

        let future_deadline = (Utc::now().timestamp() as u64) + 60;
        // min_profit を高く設定（$5 > 推定純利益 $0.91）して利益不足を確実に発生させる
        let plan = make_test_plan(dec!(0.9), dec!(5.0), future_deadline);

        let result = service.revalidate(&plan).await.unwrap();
        assert!(matches!(
            result,
            QuoteRevalidationResult::Invalid {
                reason: QuoteRevalidationFailure::ProfitBelowMinProfit { .. }
            }
        ));
    }

    #[tokio::test]
    async fn 担保価値暴落で出力不足が検出される() {
        // APT @ $0.5（暴落）、USDC @ $1 → 50 USDC の返済に足りない
        let oracle = Arc::new(
            MockOracleAdapter::new()
                .with_price("APT".to_string(), dec!(0.5))
                .with_price("USDC".to_string(), dec!(1.0)),
        );
        let service = QuoteRevalidationService::new(oracle);

        let future_deadline = (Utc::now().timestamp() as u64) + 60;
        let plan = make_test_plan(dec!(0.9), dec!(0.1), future_deadline);

        let result = service.revalidate(&plan).await.unwrap();
        assert!(matches!(
            result,
            QuoteRevalidationResult::Invalid {
                reason: QuoteRevalidationFailure::OutputBelowMinOut { .. }
            }
        ));
    }

    #[tokio::test]
    async fn 価格が維持されていれば検証通過() {
        // APT @ $10、USDC @ $1（プラン生成時と同じ価格）
        let oracle = Arc::new(
            MockOracleAdapter::new()
                .with_price("APT".to_string(), dec!(10.0))
                .with_price("USDC".to_string(), dec!(1.0)),
        );
        let service = QuoteRevalidationService::new(oracle);

        let future_deadline = (Utc::now().timestamp() as u64) + 60;
        let plan = make_test_plan(dec!(0.9), dec!(0.5), future_deadline);

        let result = service.revalidate(&plan).await.unwrap();
        assert!(matches!(result, QuoteRevalidationResult::Valid));
    }
}
