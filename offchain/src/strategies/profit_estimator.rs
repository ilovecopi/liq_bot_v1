/// 利益試算サービス
/// 保守的なバッファを込みで純利益を見積もる

use anyhow::Result;
use chrono::Utc;
use rust_decimal::Decimal;
use uuid::Uuid;

use crate::domain::{FlashLoanDecision, LiquidationCandidate, ProfitEstimate, RiskConfig};
use crate::strategies::asset_selector::AssetSelection;

/// 利益試算パラメータ
#[derive(Debug, Clone)]
pub struct ProfitEstimateParams {
    /// 担保アセット単価 USD
    pub collateral_price_usd: Decimal,
    /// デット資産単価 USD
    pub debt_price_usd: Decimal,
    /// 返済額 USD
    pub repay_amount_usd: Decimal,
    /// ガス見積コスト USD
    pub gas_cost_usd: Decimal,
    /// フラッシュローン判断
    pub flash_loan: FlashLoanDecision,
}

/// 利益試算サービス
pub struct ProfitEstimator {
    risk_config: RiskConfig,
}

impl ProfitEstimator {
    pub fn new(risk_config: RiskConfig) -> Self {
        Self { risk_config }
    }

    /// 純利益を保守的に試算
    ///
    /// 純利益 = 清算ボーナス − フラッシュローンプレミアム − スワップコスト − スリッページ − ガス
    pub fn estimate(
        &self,
        candidate: &LiquidationCandidate,
        selection: &AssetSelection,
        params: &ProfitEstimateParams,
    ) -> Result<ProfitEstimate> {
        // 清算ボーナス率（例: 10500 bps = 105% → bonus_rate = 1.05）
        let bonus_rate = Decimal::from(selection.liquidation_bonus_bps) / Decimal::from(10000u32);

        // 受取担保 USD（ボーナス込み）
        let collateral_received_usd = params.repay_amount_usd * bonus_rate;

        // 清算ボーナス USD（粗利 = 受取担保 - 返済コスト）
        let bonus_usd = collateral_received_usd - params.repay_amount_usd;

        // フラッシュローンプレミアム USD
        // フラッシュローン使用時のみ発生（返済額に対する手数料）
        let flash_loan_fee_usd = match &params.flash_loan {
            FlashLoanDecision::Use { fee_bps, .. } => {
                params.repay_amount_usd * Decimal::from(*fee_bps) / Decimal::from(10000u32)
            }
            _ => Decimal::ZERO,
        };

        // スリッページコスト USD（市場インパクト、受取担保額に対する割合）
        let slippage_cost_usd = collateral_received_usd
            * Decimal::from(self.risk_config.slippage_buffer_bps)
            / Decimal::from(10000u32);

        // スワップコスト USD（DEX プロトコル手数料、受取担保額に対する割合）
        let swap_cost_usd = collateral_received_usd
            * Decimal::from(self.risk_config.dex_fee_bps)
            / Decimal::from(10000u32);

        // ガスコスト（バッファ込み）
        let gas_cost_buffered = params.gas_cost_usd * self.risk_config.gas_buffer_multiplier;

        // 純利益（保守的、全コスト控除後）
        let net_profit_usd = bonus_usd
            - flash_loan_fee_usd
            - slippage_cost_usd
            - swap_cost_usd
            - gas_cost_buffered;

        tracing::info!(
            candidate_id = %candidate.candidate_id,
            user = %candidate.user,
            debt_asset = %selection.debt_asset,
            collateral_asset = %selection.collateral_asset,
            repay_usd = %params.repay_amount_usd,
            bonus_usd = %bonus_usd,
            flash_loan_fee_usd = %flash_loan_fee_usd,
            slippage_cost_usd = %slippage_cost_usd,
            swap_cost_usd = %swap_cost_usd,
            gas_cost_usd = %gas_cost_buffered,
            net_profit_usd = %net_profit_usd,
            "利益試算完了"
        );

        let estimate = ProfitEstimate {
            estimate_id: Uuid::new_v4(),
            candidate_id: candidate.candidate_id,
            collateral_asset: selection.collateral_asset.clone(),
            debt_asset: selection.debt_asset.clone(),
            repay_amount: params.repay_amount_usd / params.debt_price_usd,
            collateral_received: collateral_received_usd / params.collateral_price_usd,
            collateral_received_usd,
            repay_cost_usd: params.repay_amount_usd,
            bonus_usd,
            gas_cost_usd: gas_cost_buffered,
            flash_loan_fee_usd,
            slippage_cost_usd,
            swap_cost_usd,
            net_profit_usd,
            estimated_at: Utc::now(),
        };

        Ok(estimate)
    }

    /// 優先度スコアを計算（高いほど先に実行）
    pub fn compute_priority_score(
        &self,
        hf: Decimal,
        net_profit_usd: Decimal,
    ) -> Decimal {
        // スコア = 純利益 / HF（HFが低いほど緊急度高）
        if hf == Decimal::ZERO {
            return net_profit_usd * Decimal::new(100, 0);
        }
        net_profit_usd / hf
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::WatchStatus;
    use crate::strategies::asset_selector::AssetSelection;
    use rust_decimal_macros::dec;

    fn make_candidate() -> LiquidationCandidate {
        use crate::domain::UserPosition;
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
                reserves: vec![],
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
    fn 純利益が保守的に計算される() {
        let estimator = ProfitEstimator::new(RiskConfig::default());
        let candidate = make_candidate();
        let selection = AssetSelection {
            debt_asset: "USDC".to_string(),
            collateral_asset: "APT".to_string(),
            debt_usd: dec!(100),
            collateral_usd: dec!(150),
            liquidation_bonus_bps: 10500, // 5% ボーナス
            score: dec!(5),
        };
        let params = ProfitEstimateParams {
            collateral_price_usd: dec!(10),
            debt_price_usd: dec!(1),
            repay_amount_usd: dec!(50), // $50 返済
            gas_cost_usd: dec!(1),
            flash_loan: FlashLoanDecision::OwnFunds,
        };

        let result = estimator.estimate(&candidate, &selection, &params);
        assert!(result.is_ok());
        let estimate = result.unwrap();

        // 受取担保 = $50 × 1.05 = $52.5
        // ボーナス = $52.5 - $50 = $2.5
        assert_eq!(estimate.bonus_usd, dec!(2.5));
        // スリッページ = $52.5 × 50/10000 = $0.2625
        assert_eq!(estimate.slippage_cost_usd, dec!(0.2625));
        // スワップコスト (DEX 手数料) = $52.5 × 25/10000 = $0.13125
        assert_eq!(estimate.swap_cost_usd, dec!(0.13125));
        // フラッシュローン手数料 = $0（自己資金）
        assert_eq!(estimate.flash_loan_fee_usd, Decimal::ZERO);
        // ガス = $1 × 1.20 = $1.2
        assert_eq!(estimate.gas_cost_usd, dec!(1.2));
        // 純利益 = $2.5 - $0.2625 - $0.13125 - $0 - $1.2 = $0.90625
        assert_eq!(estimate.net_profit_usd, dec!(0.90625));
        assert!(estimate.net_profit_usd > Decimal::ZERO);
    }

    #[test]
    fn フラッシュローン使用時に手数料が純利益から控除される() {
        let estimator = ProfitEstimator::new(RiskConfig::default());
        let candidate = make_candidate();
        let selection = AssetSelection {
            debt_asset: "USDC".to_string(),
            collateral_asset: "APT".to_string(),
            debt_usd: dec!(100),
            collateral_usd: dec!(150),
            liquidation_bonus_bps: 10500,
            score: dec!(5),
        };
        let params_own = ProfitEstimateParams {
            collateral_price_usd: dec!(10),
            debt_price_usd: dec!(1),
            repay_amount_usd: dec!(50),
            gas_cost_usd: dec!(1),
            flash_loan: FlashLoanDecision::OwnFunds,
        };
        let params_flash = ProfitEstimateParams {
            flash_loan: FlashLoanDecision::Use {
                provider: "Aave".to_string(),
                fee_bps: 9,
            },
            ..params_own.clone()
        };

        let own = estimator.estimate(&candidate, &selection, &params_own).unwrap();
        let flash = estimator.estimate(&candidate, &selection, &params_flash).unwrap();

        // フラッシュローン使用時の方が手数料分だけ純利益が低い
        assert!(flash.net_profit_usd < own.net_profit_usd);
        // フラッシュローンプレミアム = $50 × 9/10000 = $0.045
        assert_eq!(flash.flash_loan_fee_usd, dec!(0.045));
        assert_eq!(own.flash_loan_fee_usd, Decimal::ZERO);
    }
}
