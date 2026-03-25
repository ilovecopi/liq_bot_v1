/// 再検証サービス
/// 実行前に候補の HF を最新データで再チェック

use anyhow::Result;
use chrono::Utc;
use rust_decimal::Decimal;
use std::sync::Arc;

use crate::adapters::aave_view::AaveViewPort;
use crate::domain::{AptosAddress, LiquidationCandidate, RiskConfig, SkipReason, RAY};

/// 再検証結果
#[derive(Debug)]
pub enum RevalidationResult {
    /// まだ候補（実行可能）
    StillCandidate { hf: Decimal },
    /// 候補外（HF が閾値を超えた）
    NotCandidate { hf: Decimal },
    /// スキップすべき理由あり
    Skip { reason: SkipReason },
    /// データが古い
    StaleData { age_secs: u64 },
}

/// 再検証サービス
pub struct RevalidationService {
    aave_view: Arc<dyn AaveViewPort>,
    risk_config: RiskConfig,
    stale_threshold_secs: u64,
}

impl RevalidationService {
    pub fn new(
        aave_view: Arc<dyn AaveViewPort>,
        risk_config: RiskConfig,
        stale_threshold_secs: u64,
    ) -> Self {
        Self {
            aave_view,
            risk_config,
            stale_threshold_secs,
        }
    }

    /// 候補の HF を再検証
    pub async fn revalidate_candidate(
        &self,
        candidate: &LiquidationCandidate,
    ) -> Result<RevalidationResult> {
        // データ鮮度チェック
        let age_secs = (Utc::now() - candidate.position.captured_at).num_seconds() as u64;
        if age_secs > self.stale_threshold_secs {
            tracing::warn!(
                candidate_id = %candidate.candidate_id,
                user = %candidate.user,
                age_secs = age_secs,
                threshold_secs = self.stale_threshold_secs,
                "データが古いため再検証をスキップ"
            );
            return Ok(RevalidationResult::StaleData { age_secs });
        }

        // 最新 HF を取得
        let account_data = self
            .aave_view
            .get_account_data(&candidate.user)
            .await
            .map_err(|e| {
                anyhow::anyhow!(
                    "再検証アカウントデータ取得失敗 user={}: {}",
                    candidate.user,
                    e
                )
            })?;

        let hf = if account_data.health_factor_ray == u128::MAX {
            // 借入なし（清算済み等）
            tracing::info!(
                candidate_id = %candidate.candidate_id,
                user = %candidate.user,
                "再検証: 借入なし（清算済みの可能性）"
            );
            return Ok(RevalidationResult::NotCandidate {
                hf: Decimal::new(i64::MAX, 0),
            });
        } else {
            Decimal::from(account_data.health_factor_ray) / Decimal::from(RAY)
        };

        tracing::info!(
            candidate_id = %candidate.candidate_id,
            user = %candidate.user,
            hf_at_detection = %candidate.hf_at_detection,
            hf_current = %hf,
            "再検証完了"
        );

        if hf >= self.risk_config.hf_execute_threshold {
            Ok(RevalidationResult::NotCandidate { hf })
        } else {
            Ok(RevalidationResult::StillCandidate { hf })
        }
    }

    /// プリフライト再検証（実行直前の最終チェック）
    pub async fn preflight_revalidate(
        &self,
        user: &AptosAddress,
        candidate_id: &uuid::Uuid,
    ) -> Result<Decimal> {
        let account_data = self
            .aave_view
            .get_account_data(user)
            .await
            .map_err(|e| {
                anyhow::anyhow!(
                    "プリフライト再検証失敗 user={}: {}",
                    user,
                    e
                )
            })?;

        let hf = if account_data.health_factor_ray == u128::MAX {
            anyhow::bail!("プリフライト: 借入なし（清算不要）user={}", user);
        } else {
            Decimal::from(account_data.health_factor_ray) / Decimal::from(RAY)
        };

        tracing::info!(
            candidate_id = %candidate_id,
            user = %user,
            hf_preflight = %hf,
            "プリフライト再検証完了"
        );

        if hf >= self.risk_config.hf_execute_threshold {
            anyhow::bail!(
                "プリフライト: HF が閾値超え user={} hf={} threshold={}",
                user,
                hf,
                self.risk_config.hf_execute_threshold
            );
        }

        Ok(hf)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapters::aave_view::{AaveAccountData, MockAaveViewAdapter};
    use crate::domain::{UserPosition, WatchStatus};
    use chrono::Utc;
    use rust_decimal_macros::dec;
    use uuid::Uuid;

    fn make_candidate(hf_ray: u128) -> LiquidationCandidate {
        LiquidationCandidate {
            candidate_id: Uuid::new_v4(),
            user: "0xtest".to_string(),
            hf_at_detection: Decimal::from(hf_ray) / Decimal::from(RAY),
            detected_at: Utc::now(),
            source_age_secs: 0,
            status: WatchStatus::Candidate,
            position: UserPosition {
                id: Uuid::new_v4(),
                user: "0xtest".to_string(),
                reserves: vec![],
                health_factor: Decimal::from(hf_ray) / Decimal::from(RAY),
                total_collateral_usd: dec!(100),
                total_debt_usd: dec!(110),
                liquidatable_collateral_usd: dec!(100),
                captured_at: Utc::now(),
                build_elapsed_secs: 0,
            },
        }
    }

    #[tokio::test]
    async fn hfが閾値超えで候補外と判定される() {
        let account_data = AaveAccountData {
            total_collateral_base: 0,
            total_debt_base: 0,
            available_borrow_base: 0,
            current_liquidation_threshold: 0,
            ltv: 0,
            health_factor_ray: (RAY as u128) * 110 / 100, // HF = 1.10
        };

        let aave_view = Arc::new(
            MockAaveViewAdapter::new()
                .with_account_data("0xtest".to_string(), account_data),
        );

        let service = RevalidationService::new(
            aave_view,
            RiskConfig::default(),
            60,
        );

        let candidate = make_candidate((RAY as u128) * 95 / 100);
        let result = service.revalidate_candidate(&candidate).await.unwrap();

        matches!(result, RevalidationResult::NotCandidate { .. });
    }

    #[tokio::test]
    async fn hfが閾値以下で候補として確認される() {
        let account_data = AaveAccountData {
            total_collateral_base: 0,
            total_debt_base: 0,
            available_borrow_base: 0,
            current_liquidation_threshold: 0,
            ltv: 0,
            health_factor_ray: (RAY as u128) * 95 / 100, // HF = 0.95
        };

        let aave_view = Arc::new(
            MockAaveViewAdapter::new()
                .with_account_data("0xtest".to_string(), account_data),
        );

        let service = RevalidationService::new(
            aave_view,
            RiskConfig::default(),
            60,
        );

        let candidate = make_candidate((RAY as u128) * 95 / 100);
        let result = service.revalidate_candidate(&candidate).await.unwrap();

        matches!(result, RevalidationResult::StillCandidate { .. });
    }
}
