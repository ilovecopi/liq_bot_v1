/// ドメインモジュール
/// ビジネスロジックの中核となる型定義

pub mod enums;

use chrono::{DateTime, Utc};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub use enums::*;

/// Aptos アドレス（文字列表現）
pub type AptosAddress = String;

/// アセットタイプ（Move の型パス）
pub type AssetType = String;

/// RAY 単位定数（1e27）: Aave の内部精度
/// HF・金利・インデックスなどの変換に使用
pub const RAY: u128 = 1_000_000_000_000_000_000_000_000_000;

/// リザーブのスナップショット（市場状態）
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReserveSnapshot {
    pub id: Uuid,
    /// アセットタイプ
    pub asset_type: AssetType,
    /// アセットシンボル（表示用）
    pub symbol: String,
    /// 総借入残高（アセット単位、10^decimals で除算済み）
    pub total_debt_amount: Decimal,
    /// 清算ボーナス率（bps）
    pub liquidation_bonus_bps: u32,
    /// 清算閾値（LTV、bps）
    pub liquidation_threshold_bps: u32,
    /// LTV（bps）
    pub ltv_bps: u32,
    /// 現在の USD 価格
    pub price_usd: Decimal,
    /// 価格のデシマル
    pub decimals: u8,
    /// 清算に利用可能か
    pub is_active: bool,
    /// 借入可能か
    pub borrowing_enabled: bool,
    /// 担保として使用可能か
    pub collateral_enabled: bool,
    /// スナップショット取得時刻
    pub captured_at: DateTime<Utc>,
}

/// ユーザーのアセット別ポジション
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UserReservePosition {
    /// アセットタイプ
    pub asset_type: AssetType,
    /// 供給残高（アセット単位）
    pub supplied_amount: Decimal,
    /// 可変金利借入残高
    pub variable_debt_amount: Decimal,
    /// 安定金利借入残高
    pub stable_debt_amount: Decimal,
    /// 担保として有効化されているか
    pub collateral_enabled: bool,
    /// 供給残高 USD 換算（スナップショット時）
    pub supplied_usd: Decimal,
    /// 借入残高 USD 換算（スナップショット時）
    pub debt_usd: Decimal,
}

impl UserReservePosition {
    /// 総借入残高
    pub fn total_debt_amount(&self) -> Decimal {
        self.variable_debt_amount + self.stable_debt_amount
    }
}

/// ユーザーの統合ポジション
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UserPosition {
    pub id: Uuid,
    /// ユーザーアドレス
    pub user: AptosAddress,
    /// アセット別ポジション一覧
    pub reserves: Vec<UserReservePosition>,
    /// ヘルスファクター
    pub health_factor: Decimal,
    /// 総担保 USD
    pub total_collateral_usd: Decimal,
    /// 総借入 USD
    pub total_debt_usd: Decimal,
    /// 清算可能担保 USD（清算閾値加重）
    pub liquidatable_collateral_usd: Decimal,
    /// データ取得完了時刻（鮮度判定は is_stale() で captured_at を基準に計算）
    pub captured_at: DateTime<Utc>,
    /// スナップショット構築にかかった処理時間（秒）。データ鮮度ではないことに注意
    pub build_elapsed_secs: u64,
}

impl UserPosition {
    /// データが古いか判定（captured_at からの経過秒数で判断）
    pub fn is_stale(&self, threshold_secs: u64) -> bool {
        let age_secs = (chrono::Utc::now() - self.captured_at)
            .num_seconds()
            .max(0) as u64;
        age_secs > threshold_secs
    }
}

/// リスク設定（システム全体の閾値・バッファ）
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RiskConfig {
    /// HF ウォッチ閾値
    pub hf_watch_threshold: Decimal,
    /// HF 実行閾値
    pub hf_execute_threshold: Decimal,
    /// 最低利益 USD
    pub min_profit_usd: Decimal,
    /// ガスバッファ倍率
    pub gas_buffer_multiplier: Decimal,
    /// スリッページバッファ bps
    pub slippage_buffer_bps: u32,
    /// フラッシュローン手数料 bps（フラッシュローンプレミアム）
    pub flash_loan_fee_bps: u32,
    /// DEX プロトコル手数料 bps（スワップコスト）
    pub dex_fee_bps: u32,
    /// 最大清算比率（借入の何割まで清算可能か、通常 50%）
    pub max_liquidation_ratio: Decimal,
}

impl Default for RiskConfig {
    fn default() -> Self {
        Self {
            hf_watch_threshold: Decimal::new(110, 2),
            hf_execute_threshold: Decimal::new(100, 2),
            min_profit_usd: Decimal::new(10, 0),
            gas_buffer_multiplier: Decimal::new(120, 2),
            slippage_buffer_bps: 50,
            flash_loan_fee_bps: 9,
            dex_fee_bps: 25, // 0.25% DEX プロトコル手数料（LiquidSwap 等の標準値）
            max_liquidation_ratio: Decimal::new(50, 2), // 50%
        }
    }
}

/// 清算候補
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LiquidationCandidate {
    pub candidate_id: Uuid,
    /// ユーザーアドレス
    pub user: AptosAddress,
    /// 検出時の HF
    pub hf_at_detection: Decimal,
    /// 検出時刻
    pub detected_at: DateTime<Utc>,
    /// 検出時点でのポジションの鮮度（ログ・分析用）。is_stale() は position.captured_at を使用
    pub source_age_secs: u64,
    /// ウォッチステータス
    pub status: WatchStatus,
    /// ユーザーポジションのスナップショット
    pub position: UserPosition,
}

/// 利益試算
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProfitEstimate {
    pub estimate_id: Uuid,
    pub candidate_id: Uuid,
    /// 担保アセット
    pub collateral_asset: AssetType,
    /// デットアセット
    pub debt_asset: AssetType,
    /// 返済額（デット単位）
    pub repay_amount: Decimal,
    /// 受取担保額（担保単位）
    pub collateral_received: Decimal,
    /// 受取担保 USD
    pub collateral_received_usd: Decimal,
    /// 返済コスト USD
    pub repay_cost_usd: Decimal,
    /// 清算ボーナス USD（粗利）
    pub bonus_usd: Decimal,
    /// ガスコスト USD（バッファ込み見積）
    pub gas_cost_usd: Decimal,
    /// フラッシュローンプレミアム USD（フラッシュローン手数料）
    pub flash_loan_fee_usd: Decimal,
    /// スリッページコスト USD（市場インパクト）
    pub slippage_cost_usd: Decimal,
    /// スワップコスト USD（DEX プロトコル手数料）
    pub swap_cost_usd: Decimal,
    /// 純利益 USD（全コスト控除後の保守的試算）
    /// = bonus_usd - flash_loan_fee_usd - slippage_cost_usd - swap_cost_usd - gas_cost_usd
    pub net_profit_usd: Decimal,
    /// 推定時刻
    pub estimated_at: DateTime<Utc>,
}

impl ProfitEstimate {
    /// 利益が最低閾値を超えているか
    pub fn is_profitable(&self, min_profit_usd: Decimal) -> bool {
        self.net_profit_usd >= min_profit_usd
    }
}

/// 実行プラン
///
/// オンチェーン ABI との対応:
///   user              → target_user: address
///   debt_asset        → debt_asset: address
///   collateral_asset  → collateral_asset: address
///   repay_amount_raw  → debt_to_cover: u256
///   flash_loan        → use_flash_loan: bool, flash_loan_asset: address, flash_loan_amount: u256
///   dex_id            → dex_id: u8
///   swap_params       → swap_params: vector<u8>
///   min_out           → min_out: u256
///   min_profit_raw    → min_profit: u256
///   deadline          → deadline: u64
///   (min_profit_usd は再検証のみ使用、オンチェーンには渡さない)
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExecutionPlan {
    pub plan_id: Uuid,
    pub candidate_id: Uuid,
    /// 対象ユーザー (on-chain: target_user)
    pub user: AptosAddress,
    /// デットアセット (on-chain: debt_asset)
    pub debt_asset: AssetType,
    /// 担保アセット (on-chain: collateral_asset)
    pub collateral_asset: AssetType,
    /// 返済額 raw 単位 (on-chain: debt_to_cover: u256)
    pub repay_amount_raw: u128,
    /// フラッシュローン判断（→ use_flash_loan / flash_loan_asset / flash_loan_amount を導出）
    pub flash_loan: FlashLoanDecision,
    /// 利益試算（オフチェーン計算）
    pub profit_estimate: ProfitEstimate,
    /// プランステータス
    pub status: PlanStatus,
    /// 検出時 HF
    pub hf_at_detection: Decimal,
    /// プリフライト時 HF（検証後）
    pub hf_at_preflight: Option<Decimal>,
    /// 作成時刻
    pub created_at: DateTime<Utc>,
    /// 更新時刻
    pub updated_at: DateTime<Utc>,
    /// 優先度スコア（高いほど優先）
    pub priority_score: Decimal,
    // ── オンチェーン ABI 直接対応フィールド ─────────────────────────────
    /// DEX 識別子 (on-chain: dex_id: u8)
    pub dex_id: u8,
    /// DEX スワップパラメータ（不透明バイト列、on-chain: swap_params: vector<u8>）
    /// DEX アダプターが解釈する。オフチェーンでは内容を解釈しない。
    pub swap_params: Vec<u8>,
    /// 最小受取量 raw 単位、スリッページ保護 (on-chain: min_out: u256)
    pub min_out: u128,
    /// 最低利益 USD（オフチェーン再検証のみ使用、オンチェーンには送らない）
    pub min_profit_usd: Decimal,
    /// 最低利益 raw 単位（on-chain: min_profit: u256、デットアセット単位）
    pub min_profit_raw: u128,
    /// 実行期限 Unix タイムスタンプ 秒 (on-chain: deadline: u64)
    pub deadline: u64,
}

/// トランザクション試行記録
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TxAttempt {
    pub attempt_id: Uuid,
    pub plan_id: Uuid,
    /// 試行番号（1始まり）
    pub attempt_number: u32,
    /// ステータス
    pub status: PlanStatus,
    /// トランザクションハッシュ（送信後）
    pub tx_hash: Option<String>,
    /// スキップ理由
    pub skip_reason: Option<SkipReason>,
    /// 中断理由
    pub abort_reason: Option<AbortReason>,
    /// キューへの投入時刻
    pub enqueued_at: DateTime<Utc>,
    /// 送信試行時刻
    pub submitted_at: Option<DateTime<Utc>>,
    /// 完了時刻
    pub completed_at: Option<DateTime<Utc>>,
    /// キュー待機時間（秒）
    pub queue_wait_secs: Option<u64>,
    /// 実際のガスコスト USD
    pub actual_gas_cost_usd: Option<Decimal>,
    /// 実際の利益 USD
    pub actual_profit_usd: Option<Decimal>,
}
