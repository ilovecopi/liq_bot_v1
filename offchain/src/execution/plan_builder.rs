/// 実行プランビルダー
/// 清算候補から ExecutionPlan を構築する

use anyhow::Result;
use chrono::Utc;
use rust_decimal::Decimal;
use std::sync::Arc;
use uuid::Uuid;

use crate::adapters::oracle::OraclePort;
use crate::domain::{ExecutionPlan, LiquidationCandidate, PlanStatus, RiskConfig};
use crate::storage::PlanRepository;
use crate::strategies::asset_selector::{AssetSelector, AssetSelectorConfig};
use crate::strategies::flash_loan::{FlashLoanDecider, FlashLoanParams};
use crate::strategies::profit_estimator::{ProfitEstimateParams, ProfitEstimator};
use crate::strategies::repay_sizer::{RepaySizeParams, RepaySizer};
use crate::strategies::swap_planner::{DefaultDexAdapter, SwapPlanner};

/// プランビルダー設定
pub struct PlanBuilderConfig {
    pub available_own_funds_usd: Decimal,
    pub flash_loan_provider: String,
    pub flash_loan_available: bool,
    pub gas_cost_usd: Decimal,
    /// スワップ DEX 識別子 (on-chain: dex_id: u8)
    pub dex_id: u8,
    /// スワップ実行期限（秒）: プラン生成時刻からの有効時間 (on-chain: deadline: u64)
    pub swap_deadline_secs: u64,
}

impl Default for PlanBuilderConfig {
    fn default() -> Self {
        Self {
            available_own_funds_usd: Decimal::ZERO,
            flash_loan_provider: "Aave".to_string(),
            flash_loan_available: true,
            gas_cost_usd: Decimal::new(1, 0), // $1 ガス見積
            dex_id: 0u8, // TODO: 設定ファイルから読み込む
            swap_deadline_secs: 60,
        }
    }
}

/// 実行プランビルダー
/// プリフライト検証は Orchestrator 側の RevalidationService が担う
pub struct PlanBuilder {
    oracle: Arc<dyn OraclePort>,
    plan_repo: Arc<dyn PlanRepository>,
    risk_config: RiskConfig,
    builder_config: PlanBuilderConfig,
}

impl PlanBuilder {
    pub fn new(
        oracle: Arc<dyn OraclePort>,
        plan_repo: Arc<dyn PlanRepository>,
        risk_config: RiskConfig,
        builder_config: PlanBuilderConfig,
    ) -> Self {
        Self {
            oracle,
            plan_repo,
            risk_config,
            builder_config,
        }
    }

    /// 清算候補から実行プランを構築
    pub async fn build(
        &self,
        candidate: &LiquidationCandidate,
        reserve_snapshots: &[crate::domain::ReserveSnapshot],
    ) -> Result<ExecutionPlan> {
        // 1. アセット選択
        let asset_config = AssetSelectorConfig {
            whitelist: Default::default(),
            blacklist: Default::default(),
            min_debt_usd: Decimal::new(1, 0),
            min_collateral_usd: Decimal::new(1, 0),
        };
        let selector = AssetSelector::new(asset_config);
        let selection = selector.select(candidate, reserve_snapshots)?;

        // 2. 価格取得
        let debt_price = self.oracle.get_price(&selection.debt_asset).await?;
        let collateral_price = self.oracle.get_price(&selection.collateral_asset).await?;

        // 3. 返済額計算
        let sizer = RepaySizer::new(self.risk_config.max_liquidation_ratio);
        let repay_params = RepaySizeParams {
            total_debt_usd: candidate.position.total_debt_usd,
            debt_asset_usd: selection.debt_usd,
            debt_price_usd: debt_price.price_usd,
            debt_decimals: debt_price.decimals,
            max_liquidation_ratio: self.risk_config.max_liquidation_ratio,
        };
        let repay_amount = sizer.compute_repay_amount(&repay_params);
        let repay_amount_usd = repay_amount * debt_price.price_usd;
        let repay_amount_raw = sizer.to_raw_amount(repay_amount, debt_price.decimals);

        // 4. フラッシュローン判断
        let flash_decider = FlashLoanDecider::new(self.risk_config.flash_loan_fee_bps);
        let flash_params = FlashLoanParams {
            repay_amount_usd,
            available_own_funds_usd: self.builder_config.available_own_funds_usd,
            flash_loan_fee_bps: self.risk_config.flash_loan_fee_bps,
            flash_loan_available: self.builder_config.flash_loan_available,
            provider: self.builder_config.flash_loan_provider.clone(),
        };
        let flash_loan = flash_decider.decide(&flash_params);

        // 5. 利益試算（フラッシュローンプレミアム・スワップコスト・スリッページ・ガスを全て含む）
        let estimator = ProfitEstimator::new(self.risk_config.clone());
        let estimate_params = ProfitEstimateParams {
            collateral_price_usd: collateral_price.price_usd,
            debt_price_usd: debt_price.price_usd,
            repay_amount_usd,
            gas_cost_usd: self.builder_config.gas_cost_usd,
            flash_loan: flash_loan.clone(),
        };
        let profit_estimate = estimator.estimate(candidate, &selection, &estimate_params)?;

        // 6. スワッププラン構築
        // 清算で受け取った担保アセットをデットアセットへスワップするルートを決定する
        let swap_planner = SwapPlanner::new(
            Box::new(DefaultDexAdapter::new(self.builder_config.dex_id)),
            self.risk_config.clone(),
            self.builder_config.swap_deadline_secs,
        );
        // 担保受取量の raw 単位を計算（スワップ売却量として使用）
        let collateral_raw =
            sizer.to_raw_amount(profit_estimate.collateral_received, collateral_price.decimals);
        let swap_plan = swap_planner.plan(
            &selection.collateral_asset,
            &selection.debt_asset,
            collateral_raw,
            collateral_price.price_usd,
            debt_price.price_usd,
        )?;

        // min_profit_raw: オンチェーン min_profit: u256 に対応する raw デット単位の利益閾値
        // = floor(min_profit_usd / debt_price_usd * 10^debt_decimals)
        let min_profit_raw = {
            let factor =
                Decimal::from(10u64.pow(u32::from(debt_price.decimals)));
            (self.risk_config.min_profit_usd / debt_price.price_usd * factor)
                .floor()
                .to_string()
                .parse::<u128>()
                .unwrap_or(0)
        };

        // 7. 優先度スコア
        let priority_score = estimator.compute_priority_score(
            candidate.hf_at_detection,
            profit_estimate.net_profit_usd,
        );

        let now = Utc::now();
        let plan = ExecutionPlan {
            plan_id: Uuid::new_v4(),
            candidate_id: candidate.candidate_id,
            user: candidate.user.clone(),
            debt_asset: selection.debt_asset,
            collateral_asset: selection.collateral_asset,
            repay_amount_raw,
            flash_loan,
            profit_estimate,
            status: PlanStatus::Created,
            hf_at_detection: candidate.hf_at_detection,
            hf_at_preflight: None,
            created_at: now,
            updated_at: now,
            priority_score,
            dex_id: swap_plan.dex_id,
            swap_params: swap_plan.swap_params,
            min_out: swap_plan.min_out,
            min_profit_usd: self.risk_config.min_profit_usd,
            min_profit_raw,
            deadline: swap_plan.deadline,
        };

        // 7. リポジトリに保存
        self.plan_repo.save(&plan).await?;

        tracing::info!(
            plan_id = %plan.plan_id,
            candidate_id = %plan.candidate_id,
            user = %plan.user,
            debt_asset = %plan.debt_asset,
            collateral_asset = %plan.collateral_asset,
            repay_amount_raw = plan.repay_amount_raw,
            net_profit_usd = %plan.profit_estimate.net_profit_usd,
            priority_score = %plan.priority_score,
            "実行プラン構築完了"
        );

        Ok(plan)
    }
}
