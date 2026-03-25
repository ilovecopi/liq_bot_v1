/// 構造化ロギング初期化
/// tracing + tracing-subscriber を使用

use anyhow::Result;
use tracing_subscriber::{fmt, prelude::*, EnvFilter};

/// ロギングを初期化する
pub fn init_logging(log_level: &str, json_logs: bool) -> Result<()> {
    let env_filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new(log_level));

    if json_logs {
        tracing_subscriber::registry()
            .with(env_filter)
            .with(fmt::layer().json().with_current_span(true))
            .init();
    } else {
        tracing_subscriber::registry()
            .with(env_filter)
            .with(
                fmt::layer()
                    .with_target(true)
                    .with_thread_ids(false)
                    .with_level(true),
            )
            .init();
    }

    tracing::info!(
        log_level = %log_level,
        json_logs = json_logs,
        "ロギング初期化完了"
    );

    Ok(())
}

/// ログカテゴリ定数（tracing target として使用）
pub mod log_target {
    pub const MARKET_DATA: &str = "market_data";
    pub const CANDIDATE: &str = "candidate";
    pub const PROFITABILITY: &str = "profitability";
    pub const TX_SUBMISSION: &str = "tx_submission";
    pub const EXECUTION_RESULT: &str = "execution_result";
    pub const ERROR: &str = "error";
}

/// 損失分析用ログフィールド
/// 実行結果の詳細を記録するためのヘルパー
#[derive(Debug)]
pub struct ExecutionLogFields {
    pub candidate_id: uuid::Uuid,
    pub user: String,
    pub hf_at_detection: rust_decimal::Decimal,
    pub hf_at_preflight: Option<rust_decimal::Decimal>,
    pub source_age_secs: u64,
    pub expected_profit_usd: rust_decimal::Decimal,
    pub actual_profit_usd: Option<rust_decimal::Decimal>,
    pub skip_reason: Option<String>,
    pub abort_reason: Option<String>,
    pub queue_wait_secs: Option<u64>,
}

impl ExecutionLogFields {
    /// 実行結果ログを出力
    pub fn log_result(&self) {
        tracing::info!(
            target: log_target::EXECUTION_RESULT,
            candidate_id = %self.candidate_id,
            user = %self.user,
            hf_at_detection = %self.hf_at_detection,
            hf_at_preflight = ?self.hf_at_preflight,
            source_age_secs = self.source_age_secs,
            expected_profit_usd = %self.expected_profit_usd,
            actual_profit_usd = ?self.actual_profit_usd,
            skip_reason = ?self.skip_reason,
            abort_reason = ?self.abort_reason,
            queue_wait_secs = ?self.queue_wait_secs,
            "実行結果ログ"
        );
    }
}
