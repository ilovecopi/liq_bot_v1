/// アセット選択ストラテジー
/// デット資産・担保資産の最適選択

use anyhow::Result;
use rust_decimal::Decimal;
use std::collections::HashSet;

use crate::domain::{AssetType, LiquidationCandidate, ReserveSnapshot, UserReservePosition};

/// アセット選択結果
#[derive(Debug, Clone)]
pub struct AssetSelection {
    /// 選択されたデット資産（返済する）
    pub debt_asset: AssetType,
    /// 選択された担保資産（受取る）
    pub collateral_asset: AssetType,
    /// デット資産の現在 USD 残高
    pub debt_usd: Decimal,
    /// 担保資産の現在 USD 残高
    pub collateral_usd: Decimal,
    /// 清算ボーナス率（bps）
    pub liquidation_bonus_bps: u32,
    /// 選択スコア
    pub score: Decimal,
}

/// アセット選択設定
#[derive(Debug, Clone)]
pub struct AssetSelectorConfig {
    /// 対応アセットホワイトリスト（空 = 全許可）
    pub whitelist: HashSet<AssetType>,
    /// ブラックリスト
    pub blacklist: HashSet<AssetType>,
    /// 最低デット USD（小さすぎる借入は無視）
    pub min_debt_usd: Decimal,
    /// 最低担保 USD
    pub min_collateral_usd: Decimal,
}

impl Default for AssetSelectorConfig {
    fn default() -> Self {
        Self {
            whitelist: HashSet::new(),
            blacklist: HashSet::new(),
            min_debt_usd: Decimal::new(1, 0),      // $1 以上
            min_collateral_usd: Decimal::new(1, 0), // $1 以上
        }
    }
}

/// アセット選択サービス
pub struct AssetSelector {
    config: AssetSelectorConfig,
}

impl AssetSelector {
    pub fn new(config: AssetSelectorConfig) -> Self {
        Self { config }
    }

    /// 最適なデット・担保アセットを選択
    /// 戦略: 最大ボーナス率の担保 × 最大残高のデット
    pub fn select(
        &self,
        candidate: &LiquidationCandidate,
        reserve_snapshots: &[ReserveSnapshot],
    ) -> Result<AssetSelection> {
        let reserves = &candidate.position.reserves;

        // デット候補（借入あり）
        let debt_candidates: Vec<&UserReservePosition> = reserves
            .iter()
            .filter(|r| {
                let total_debt = r.total_debt_amount();
                total_debt > Decimal::ZERO
                    && r.debt_usd >= self.config.min_debt_usd
                    && self.is_allowed(&r.asset_type)
            })
            .collect();

        if debt_candidates.is_empty() {
            anyhow::bail!("適切なデット資産なし user={}", candidate.user);
        }

        // 担保候補（担保有効化済み）
        let collateral_candidates: Vec<&UserReservePosition> = reserves
            .iter()
            .filter(|r| {
                r.collateral_enabled
                    && r.supplied_amount > Decimal::ZERO
                    && r.supplied_usd >= self.config.min_collateral_usd
                    && self.is_allowed(&r.asset_type)
            })
            .collect();

        if collateral_candidates.is_empty() {
            anyhow::bail!("適切な担保資産なし user={}", candidate.user);
        }

        // 最大借入残高のデット資産を選択
        let best_debt = debt_candidates
            .iter()
            .max_by(|a, b| a.debt_usd.cmp(&b.debt_usd))
            .unwrap();

        // 最大ボーナス率の担保資産を選択
        let best_collateral = self.select_best_collateral(&collateral_candidates, reserve_snapshots);
        let Some(best_collateral) = best_collateral else {
            anyhow::bail!("担保資産のスナップショットなし user={}", candidate.user);
        };

        let bonus_bps = reserve_snapshots
            .iter()
            .find(|s| s.asset_type == best_collateral.asset_type)
            .map(|s| s.liquidation_bonus_bps)
            .unwrap_or(10500); // デフォルト 105%

        let score = self.compute_score(best_debt, best_collateral, bonus_bps);

        tracing::info!(
            candidate_id = %candidate.candidate_id,
            user = %candidate.user,
            debt_asset = %best_debt.asset_type,
            collateral_asset = %best_collateral.asset_type,
            debt_usd = %best_debt.debt_usd,
            collateral_usd = %best_collateral.supplied_usd,
            bonus_bps = bonus_bps,
            score = %score,
            "アセット選択完了"
        );

        Ok(AssetSelection {
            debt_asset: best_debt.asset_type.clone(),
            collateral_asset: best_collateral.asset_type.clone(),
            debt_usd: best_debt.debt_usd,
            collateral_usd: best_collateral.supplied_usd,
            liquidation_bonus_bps: bonus_bps,
            score,
        })
    }

    fn select_best_collateral<'a>(
        &self,
        candidates: &[&'a UserReservePosition],
        snapshots: &[ReserveSnapshot],
    ) -> Option<&'a UserReservePosition> {
        candidates
            .iter()
            .max_by(|a, b| {
                let bonus_a = snapshots
                    .iter()
                    .find(|s| s.asset_type == a.asset_type)
                    .map(|s| s.liquidation_bonus_bps)
                    .unwrap_or(0);
                let bonus_b = snapshots
                    .iter()
                    .find(|s| s.asset_type == b.asset_type)
                    .map(|s| s.liquidation_bonus_bps)
                    .unwrap_or(0);
                bonus_a.cmp(&bonus_b)
            })
            .copied()
    }

    fn compute_score(
        &self,
        debt: &UserReservePosition,
        _collateral: &UserReservePosition,
        bonus_bps: u32,
    ) -> Decimal {
        // スコア = デット残高 × ボーナス率
        let bonus = Decimal::from(bonus_bps) / Decimal::from(10000u32);
        debt.debt_usd * bonus
    }

    fn is_allowed(&self, asset: &AssetType) -> bool {
        if self.config.blacklist.contains(asset) {
            return false;
        }
        if self.config.whitelist.is_empty() {
            return true;
        }
        self.config.whitelist.contains(asset)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::{UserPosition, WatchStatus};
    use chrono::Utc;
    use rust_decimal_macros::dec;
    use uuid::Uuid;

    fn make_candidate() -> LiquidationCandidate {
        let reserves = vec![
            UserReservePosition {
                asset_type: "USDC".to_string(),
                supplied_amount: dec!(0),
                variable_debt_amount: dec!(100),
                stable_debt_amount: dec!(0),
                collateral_enabled: false,
                supplied_usd: dec!(0),
                debt_usd: dec!(100),
            },
            UserReservePosition {
                asset_type: "APT".to_string(),
                supplied_amount: dec!(150),
                variable_debt_amount: dec!(0),
                stable_debt_amount: dec!(0),
                collateral_enabled: true,
                supplied_usd: dec!(150),
                debt_usd: dec!(0),
            },
        ];

        LiquidationCandidate {
            candidate_id: Uuid::new_v4(),
            user: "0xtest".to_string(),
            hf_at_detection: dec!(0.95),
            detected_at: Utc::now(),
            source_age_secs: 0,
            status: WatchStatus::Candidate,
            position: UserPosition {
                id: Uuid::new_v4(),
                user: "0xtest".to_string(),
                reserves,
                health_factor: dec!(0.95),
                total_collateral_usd: dec!(150),
                total_debt_usd: dec!(100),
                liquidatable_collateral_usd: dec!(150),
                captured_at: Utc::now(),
                build_elapsed_secs: 0,
            },
        }
    }

    #[test]
    fn 最大残高のデット資産と担保資産が選択される() {
        let selector = AssetSelector::new(AssetSelectorConfig::default());
        let candidate = make_candidate();
        let snapshots = vec![ReserveSnapshot {
            id: Uuid::new_v4(),
            asset_type: "APT".to_string(),
            symbol: "APT".to_string(),
            total_debt_amount: dec!(0),
            liquidation_bonus_bps: 10500,
            liquidation_threshold_bps: 8000,
            ltv_bps: 7500,
            price_usd: dec!(10),
            decimals: 8,
            is_active: true,
            borrowing_enabled: true,
            collateral_enabled: true,
            captured_at: Utc::now(),
        }];

        let result = selector.select(&candidate, &snapshots);
        assert!(result.is_ok());
        let selection = result.unwrap();
        assert_eq!(selection.debt_asset, "USDC");
        assert_eq!(selection.collateral_asset, "APT");
    }
}
