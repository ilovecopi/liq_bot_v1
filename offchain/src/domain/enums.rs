/// ドメイン列挙型・値オブジェクト

use serde::{Deserialize, Serialize};

/// ユーザーポジションの監視状態
/// MVP で実際に構築するのは: Watching, Candidate
/// Normal / Cooldown / Excluded は将来の状態管理拡張のために予約済み
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum WatchStatus {
    /// 通常状態（HF が watch 閾値以上）（将来: 定期監視リストへの追加時）
    Normal,
    /// 監視中（HF が watch 閾値を下回った）
    Watching,
    /// 清算候補（HF が execute 閾値を下回った）
    Candidate,
    /// クールダウン中（将来: WatchStatus と CooldownService の統合時）
    Cooldown,
    /// 除外済み（将来: ExclusionRepository との統合時）
    Excluded,
}

impl std::fmt::Display for WatchStatus {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Normal => write!(f, "通常"),
            Self::Watching => write!(f, "監視中"),
            Self::Candidate => write!(f, "清算候補"),
            Self::Cooldown => write!(f, "クールダウン"),
            Self::Excluded => write!(f, "除外済み"),
        }
    }
}

/// 実行プランのステータス
/// MVP で実際に使用するのは: Created → Submitting → Success / Failed / Skipped
/// 以下のバリアントはリトライキュー・有効期限管理の将来実装のために予約済み:
///   Queued, DryRunValidating, ReadyToSend, Submitted, Aborted, Expired
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PlanStatus {
    /// 作成済み（エンキュー前）
    Created,
    /// キュー待機中（将来: リトライキュー用）
    Queued,
    /// ドライラン検証中（将来: シミュレーション導入時）
    DryRunValidating,
    /// 送信準備完了（将来: 2段階送信時）
    ReadyToSend,
    /// 送信中
    Submitting,
    /// 送信済み（結果待ち）（将来: 非同期確認時）
    Submitted,
    /// 成功
    Success,
    /// 失敗（リトライ可能）
    Failed,
    /// 失敗（リトライ不可）（将来: MaxRetries 超過時）
    Aborted,
    /// スキップ（利益なし等）
    Skipped,
    /// 期限切れ（将来: プランの有効期限管理時）
    Expired,
}

impl std::fmt::Display for PlanStatus {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Created => write!(f, "作成済み"),
            Self::Queued => write!(f, "待機中"),
            Self::DryRunValidating => write!(f, "ドライラン検証中"),
            Self::ReadyToSend => write!(f, "送信準備完了"),
            Self::Submitting => write!(f, "送信中"),
            Self::Submitted => write!(f, "送信済み"),
            Self::Success => write!(f, "成功"),
            Self::Failed => write!(f, "失敗"),
            Self::Aborted => write!(f, "中断"),
            Self::Skipped => write!(f, "スキップ"),
            Self::Expired => write!(f, "期限切れ"),
        }
    }
}

/// スキップ理由
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum SkipReason {
    /// 利益が閾値以下
    InsufficientProfit {
        estimated_usd: String,
        min_usd: String,
    },
    /// HF が再検証で閾値超え
    HfAboveThreshold { hf: String },
    /// クールダウン中
    InCooldown { remaining_secs: u64 },
    /// データが古すぎる
    StaleData { age_secs: u64 },
    /// アセットがブラックリスト
    BlacklistedAsset { asset: String },
    /// 適切なデット資産なし
    NoSuitableDebtAsset,
    /// 適切な担保資産なし
    NoSuitableCollateralAsset,
    /// ドライランモード
    DryRun,
    /// その他
    Other { detail: String },
}

impl std::fmt::Display for SkipReason {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InsufficientProfit { estimated_usd, min_usd } =>
                write!(f, "利益不足: 推定{}USD < 最低{}USD", estimated_usd, min_usd),
            Self::HfAboveThreshold { hf } =>
                write!(f, "HF再検証で閾値超え: {}", hf),
            Self::InCooldown { remaining_secs } =>
                write!(f, "クールダウン中: 残り{}秒", remaining_secs),
            Self::StaleData { age_secs } =>
                write!(f, "データが古い: {}秒前", age_secs),
            Self::BlacklistedAsset { asset } =>
                write!(f, "ブラックリストアセット: {}", asset),
            Self::NoSuitableDebtAsset =>
                write!(f, "適切なデット資産なし"),
            Self::NoSuitableCollateralAsset =>
                write!(f, "適切な担保資産なし"),
            Self::DryRun =>
                write!(f, "ドライランモード"),
            Self::Other { detail } =>
                write!(f, "その他: {}", detail),
        }
    }
}

/// 中断理由
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum AbortReason {
    /// プリフライト再検証失敗
    PreflightFailed { detail: String },
    /// シミュレーション失敗
    SimulationFailed { detail: String },
    /// 最大リトライ超過
    MaxRetriesExceeded { attempts: u32 },
    /// 内部エラー
    InternalError { detail: String },
}

impl std::fmt::Display for AbortReason {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::PreflightFailed { detail } =>
                write!(f, "プリフライト失敗: {}", detail),
            Self::SimulationFailed { detail } =>
                write!(f, "シミュレーション失敗: {}", detail),
            Self::MaxRetriesExceeded { attempts } =>
                write!(f, "最大リトライ超過: {}回試行", attempts),
            Self::InternalError { detail } =>
                write!(f, "内部エラー: {}", detail),
        }
    }
}

/// クォート再検証失敗理由
/// 送信直前の最終チェックで拒否された原因を明示する
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum QuoteRevalidationFailure {
    /// 現在の担保受取 USD が フラッシュローン返済額を下回る
    OutputBelowMinOut {
        /// 現在価格での担保受取 USD 見積
        current_collateral_usd: String,
        /// フラッシュローン返済に必要な最低 USD
        required_repay_usd: String,
    },
    /// 現在価格での純利益が min_profit を下回る
    ProfitBelowMinProfit {
        /// 現在価格での推定純利益 USD
        current_profit_usd: String,
        /// 最低利益閾値 USD
        min_profit_usd: String,
    },
    /// プランの実行期限が切れた
    DeadlineExpired {
        /// プランの期限 Unix タイムスタンプ（秒）
        deadline_ts: i64,
        /// 現在時刻 Unix タイムスタンプ（秒）
        now_ts: i64,
    },
    /// オラクルからの現在価格取得に失敗
    QuoteFetchFailed { detail: String },
}

impl std::fmt::Display for QuoteRevalidationFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::OutputBelowMinOut { current_collateral_usd, required_repay_usd } =>
                write!(f, "出力不足: 現在担保{}USD < 返済必要{}USD",
                    current_collateral_usd, required_repay_usd),
            Self::ProfitBelowMinProfit { current_profit_usd, min_profit_usd } =>
                write!(f, "利益不足: 現在{}USD < 最低{}USD",
                    current_profit_usd, min_profit_usd),
            Self::DeadlineExpired { deadline_ts, now_ts } =>
                write!(f, "期限切れ: 期限={} 現在={}", deadline_ts, now_ts),
            Self::QuoteFetchFailed { detail } =>
                write!(f, "クォート取得失敗: {}", detail),
        }
    }
}

/// フラッシュローン使用判断
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum FlashLoanDecision {
    /// フラッシュローン使用
    Use { provider: String, fee_bps: u32 },
    /// フラッシュローン不使用（自己資金）
    OwnFunds,
    /// 判断不可（残高不足かつフラッシュローン不可）
    Infeasible { reason: String },
}
