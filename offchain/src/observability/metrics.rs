/// メトリクス抽象
/// MVP では構造化ログで代替、将来 Prometheus 等に差し替え可能

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

/// メトリクスコレクター
#[derive(Debug, Default)]
pub struct Metrics {
    /// スキャンしたユーザー総数
    pub users_scanned: AtomicU64,
    /// 検出した候補総数
    pub candidates_detected: AtomicU64,
    /// 作成したプラン総数
    pub plans_created: AtomicU64,
    /// スキップしたプラン数（利益不足等）
    pub plans_skipped: AtomicU64,
    /// 成功した実行数
    pub executions_success: AtomicU64,
    /// 失敗した実行数
    pub executions_failed: AtomicU64,
    /// 中断した実行数
    pub executions_aborted: AtomicU64,
    /// 総実行回数
    pub poll_cycles: AtomicU64,
}

impl Metrics {
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    pub fn increment_users_scanned(&self, n: u64) {
        self.users_scanned.fetch_add(n, Ordering::Relaxed);
    }

    pub fn increment_candidates_detected(&self) {
        self.candidates_detected.fetch_add(1, Ordering::Relaxed);
    }

    pub fn increment_plans_created(&self) {
        self.plans_created.fetch_add(1, Ordering::Relaxed);
    }

    pub fn increment_plans_skipped(&self) {
        self.plans_skipped.fetch_add(1, Ordering::Relaxed);
    }

    pub fn increment_executions_success(&self) {
        self.executions_success.fetch_add(1, Ordering::Relaxed);
    }

    pub fn increment_executions_failed(&self) {
        self.executions_failed.fetch_add(1, Ordering::Relaxed);
    }

    pub fn increment_executions_aborted(&self) {
        self.executions_aborted.fetch_add(1, Ordering::Relaxed);
    }

    pub fn increment_poll_cycles(&self) {
        self.poll_cycles.fetch_add(1, Ordering::Relaxed);
    }

    /// 現在のメトリクスをログに出力
    pub fn log_summary(&self) {
        tracing::info!(
            users_scanned = self.users_scanned.load(Ordering::Relaxed),
            candidates_detected = self.candidates_detected.load(Ordering::Relaxed),
            plans_created = self.plans_created.load(Ordering::Relaxed),
            plans_skipped = self.plans_skipped.load(Ordering::Relaxed),
            executions_success = self.executions_success.load(Ordering::Relaxed),
            executions_failed = self.executions_failed.load(Ordering::Relaxed),
            executions_aborted = self.executions_aborted.load(Ordering::Relaxed),
            poll_cycles = self.poll_cycles.load(Ordering::Relaxed),
            "メトリクスサマリー"
        );
    }
}

/// アラートルールプレースホルダー
/// 将来の PagerDuty / Slack 通知実装用
pub mod alert_rules {
    /// 高利益の候補が検出された
    pub fn on_high_profit_candidate(profit_usd: rust_decimal::Decimal) {
        if profit_usd > rust_decimal::Decimal::from(100u32) {
            tracing::warn!(
                profit_usd = %profit_usd,
                "【アラート候補】高利益候補を検出"
            );
            // TODO: 通知実装
        }
    }

    /// 連続失敗を検出
    pub fn on_consecutive_failures(count: u32) {
        if count >= 3 {
            tracing::error!(
                failure_count = count,
                "【アラート】連続失敗を検出"
            );
            // TODO: 通知実装
        }
    }

    /// ガス価格スパイク
    pub fn on_gas_spike(gas_usd: rust_decimal::Decimal, threshold_usd: rust_decimal::Decimal) {
        if gas_usd > threshold_usd {
            tracing::warn!(
                gas_usd = %gas_usd,
                threshold_usd = %threshold_usd,
                "【アラート】ガス価格スパイク"
            );
            // TODO: 通知実装
        }
    }
}
