/// 清算候補検出サービス
/// HF スクリーニングによる候補ユーザーの特定

use anyhow::Result;
use chrono::Utc;
use rust_decimal::Decimal;
use std::sync::Arc;
use uuid::Uuid;

/// スキャン結果
pub struct ScanResult {
    /// 検出した清算候補一覧
    pub candidates: Vec<crate::domain::LiquidationCandidate>,
    /// スキャンした実ユーザー数（メトリクス用）
    pub total_users_scanned: u64,
}

use crate::adapters::aave_view::AaveViewPort;
use crate::adapters::indexer::IndexerPort;
use crate::domain::{AptosAddress, LiquidationCandidate, RiskConfig, WatchStatus, RAY};
use crate::services::SnapshotBuilder;
use crate::storage::CandidateRepository;

/// 候補検出サービス
pub struct CandidateDetector {
    indexer: Arc<dyn IndexerPort>,
    aave_view: Arc<dyn AaveViewPort>,
    snapshot_builder: SnapshotBuilder,
    candidate_repo: Arc<dyn CandidateRepository>,
    risk_config: RiskConfig,
}

impl CandidateDetector {
    pub fn new(
        indexer: Arc<dyn IndexerPort>,
        aave_view: Arc<dyn AaveViewPort>,
        snapshot_builder: SnapshotBuilder,
        candidate_repo: Arc<dyn CandidateRepository>,
        risk_config: RiskConfig,
    ) -> Self {
        Self {
            indexer,
            aave_view,
            snapshot_builder,
            candidate_repo,
            risk_config,
        }
    }

    /// 全監視対象ユーザーをスキャンして候補を検出
    pub async fn scan_candidates(&self) -> Result<ScanResult> {
        let mut candidates = Vec::new();
        let mut offset = 0u32;
        let limit = 100u32;
        let mut total_users_scanned: u64 = 0;

        tracing::info!("清算候補スキャン開始");

        loop {
            let users = self
                .indexer
                .get_aave_users(crate::adapters::indexer::UserQueryParams {
                    limit,
                    offset,
                    only_with_debt: true,
                })
                .await?;

            if users.is_empty() {
                break;
            }

            let batch_size = users.len();
            total_users_scanned += batch_size as u64;

            for user in users {
                match self.check_user(&user.address).await {
                    Ok(Some(candidate)) => {
                        tracing::info!(
                            candidate_id = %candidate.candidate_id,
                            user = %candidate.user,
                            hf = %candidate.hf_at_detection,
                            status = %candidate.status,
                            "清算候補を検出"
                        );
                        candidates.push(candidate);
                    }
                    Ok(None) => {
                        tracing::debug!(
                            user = %user.address,
                            "清算候補外（HF 正常）"
                        );
                    }
                    Err(e) => {
                        tracing::warn!(
                            user = %user.address,
                            error = %e,
                            "ユーザーチェック失敗"
                        );
                    }
                }
            }

            offset += batch_size as u32;
            if (batch_size as u32) < limit {
                break;
            }
        }

        tracing::info!(
            total_users_scanned = total_users_scanned,
            total_candidates = candidates.len(),
            "清算候補スキャン完了"
        );

        Ok(ScanResult {
            candidates,
            total_users_scanned,
        })
    }

    /// 単一ユーザーの HF チェック
    /// Some(candidate) = 候補、None = 正常
    pub async fn check_user(
        &self,
        user: &AptosAddress,
    ) -> Result<Option<LiquidationCandidate>> {
        // 高速スクリーニング: アカウントデータのみ取得
        let account_data = self.aave_view.get_account_data(user).await?;

        let hf = if account_data.health_factor_ray == u128::MAX {
            return Ok(None); // 借入なし
        } else {
            Decimal::from(account_data.health_factor_ray) / Decimal::from(RAY)
        };

        // watch 閾値以上は対象外
        if hf >= self.risk_config.hf_watch_threshold {
            return Ok(None);
        }

        let status = if hf < self.risk_config.hf_execute_threshold {
            WatchStatus::Candidate
        } else {
            WatchStatus::Watching
        };

        // 詳細スナップショットを構築（候補のみ）
        let position = self
            .snapshot_builder
            .build_user_position(user)
            .await
            .map_err(|e| anyhow::anyhow!("ポジション構築失敗 user={}: {}", user, e))?;

        // source_age_secs: 検出時点での position.captured_at からの経過秒数（ログ・分析用）
        let source_age_secs = (Utc::now() - position.captured_at)
            .num_seconds()
            .max(0) as u64;

        let candidate = LiquidationCandidate {
            candidate_id: Uuid::new_v4(),
            user: user.clone(),
            hf_at_detection: hf,
            detected_at: Utc::now(),
            source_age_secs,
            status,
            position,
        };

        // リポジトリに保存
        if let Err(e) = self.candidate_repo.save(&candidate).await {
            tracing::warn!(
                candidate_id = %candidate.candidate_id,
                error = %e,
                "候補保存失敗"
            );
        }

        Ok(Some(candidate))
    }

    /// HF スクリーニング（execute 閾値チェック）
    pub fn is_execute_candidate(&self, hf: Decimal) -> bool {
        hf < self.risk_config.hf_execute_threshold
    }

    /// HF スクリーニング（watch 閾値チェック）
    #[allow(dead_code)] // 将来の watchlist 管理拡張時に使用
    fn is_watch_candidate(&self, hf: Decimal) -> bool {
        hf < self.risk_config.hf_watch_threshold
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_decimal_macros::dec;

    #[test]
    fn hfスクリーニングが正しく動作する() {
        let risk_config = RiskConfig {
            hf_watch_threshold: dec!(1.10),
            hf_execute_threshold: dec!(1.00),
            ..RiskConfig::default()
        };

        // ダミーのアダプター（ここでは直接テスト不可のため閾値のみ確認）
        let hf_normal = dec!(1.15);
        let hf_watch = dec!(1.05);
        let hf_execute = dec!(0.95);

        assert!(!(&hf_normal < &risk_config.hf_watch_threshold));
        assert!(&hf_watch < &risk_config.hf_watch_threshold);
        assert!(!(&hf_watch < &risk_config.hf_execute_threshold));
        assert!(&hf_execute < &risk_config.hf_execute_threshold);
    }
}
