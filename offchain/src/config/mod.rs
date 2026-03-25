/// 設定モジュール
/// 環境変数 + YAML/JSON から型付き設定を読み込む

use anyhow::{Context, Result};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::PathBuf;

// ── Signer ──────────────────────────────────────────────────────────────────

/// 署名者設定（operator アカウント）
///
/// dry_run = false の場合に必須。
/// 秘密鍵は環境変数 BOT__SIGNER__PRIVATE_KEY_HEX で上書き可能（推奨）。
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct SignerConfig {
    /// operator アカウントアドレス（例: "0xabcdef..."）
    pub account_address: String,
    /// Ed25519 秘密鍵（32バイト Hex、0x プレフィックスあり/なし両方対応）
    /// 本番環境では環境変数 BOT__SIGNER__PRIVATE_KEY_HEX を使用すること
    pub private_key_hex: String,
}

impl Default for SignerConfig {
    fn default() -> Self {
        Self {
            account_address: String::new(),
            private_key_hex: String::new(),
        }
    }
}

// ── Onchain ─────────────────────────────────────────────────────────────────

/// オンチェーン連携設定（デプロイ済み Move パッケージ）
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct OnchainConfig {
    /// デプロイ済み liquidation_executor モジュールのアドレス
    /// 例: "0xabcdef1234567890..."
    pub module_address: String,
    /// エントリ関数名（変更不要）
    pub entry_function: String,
    /// Aave プールアドレス（AaveViewAdapter / get_user_account_data 用）
    pub aave_pool_address: String,
    /// Aave オラクルアドレス（OracleAdapter / get_asset_price 用）
    pub oracle_address: String,
    /// 最大ガス量（デフォルト: 100_000）
    pub max_gas_amount: u64,
    /// 固定ガス単価（None = チェーンから都度取得）
    pub gas_unit_price: Option<u64>,
    /// トランザクション有効期限（秒、デフォルト: 60）
    pub tx_expiry_secs: u64,
}

impl Default for OnchainConfig {
    fn default() -> Self {
        Self {
            module_address: String::new(),
            entry_function: "executor::execute_liquidation".to_string(),
            aave_pool_address: String::new(),
            oracle_address: String::new(),
            max_gas_amount: 100_000,
            gas_unit_price: None,
            tx_expiry_secs: 60,
        }
    }
}

// ── BotConfig ────────────────────────────────────────────────────────────────

/// ボット全体の設定
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct BotConfig {
    /// RPCエンドポイント
    pub rpc: RpcConfig,
    /// インデクサーエンドポイント
    pub indexer: IndexerConfig,
    /// ポーリング設定
    pub polling: PollingConfig,
    /// ヘルスファクター閾値
    pub thresholds: ThresholdConfig,
    /// リトライ設定
    pub retry: RetryConfig,
    /// クールダウン設定
    pub cooldown: CooldownConfig,
    /// アセット設定
    pub assets: AssetFilterConfig,
    /// 実行設定
    pub execution: ExecutionConfig,
    /// オブザーバビリティ設定
    pub observability: ObservabilityConfig,
    /// オンチェーン連携設定
    pub onchain: OnchainConfig,
    /// 署名者設定（dry_run=false の場合に必須）
    pub signer: SignerConfig,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct RpcConfig {
    /// Aptos フルノード REST エンドポイント（/v1 を含む完全 URL）
    /// 例: "https://fullnode.mainnet.aptoslabs.com/v1"
    pub fullnode_url: String,
    /// タイムアウト（秒）
    pub timeout_secs: u64,
    /// 最大同時リクエスト数
    pub max_concurrent_requests: usize,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct IndexerConfig {
    /// Aptos インデクサー GraphQL エンドポイント
    pub graphql_url: String,
    /// API キー（オプション）
    pub api_key: Option<String>,
    /// タイムアウト（秒）
    pub timeout_secs: u64,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct PollingConfig {
    /// 監視ポーリング間隔（秒）
    pub poll_interval_secs: u64,
    /// 候補再検証間隔（秒）
    pub revalidation_interval_secs: u64,
    /// 古いデータ許容閾値（秒）
    pub stale_data_threshold_secs: u64,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct ThresholdConfig {
    /// ウォッチリスト追加 HF 閾値（例: 1.1 以下で監視開始）
    pub hf_watch: Decimal,
    /// 実行対象 HF 閾値（例: 1.0 以下で清算対象）
    pub hf_execute: Decimal,
    /// 最低期待利益（USD）
    pub min_expected_profit_usd: Decimal,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct RetryConfig {
    /// 最大リトライ回数
    pub max_retries: u32,
    /// リトライ間隔の初期値（秒）
    pub initial_backoff_secs: u64,
    /// 最大バックオフ（秒）
    pub max_backoff_secs: u64,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct CooldownConfig {
    /// ユーザーごとのクールダウン（秒）
    pub per_user_cooldown_secs: u64,
    /// 失敗後のクールダウン（秒）
    pub failure_cooldown_secs: u64,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct AssetFilterConfig {
    /// ホワイトリスト（空の場合は全アセット許可）
    pub whitelist: HashSet<String>,
    /// ブラックリスト
    pub blacklist: HashSet<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct ExecutionConfig {
    /// 最大同時実行数
    pub max_concurrent_executions: usize,
    /// ドライランモード（true = 送信しない / false = 実際に送信）
    pub dry_run: bool,
    /// シミュレーションモード（オンチェーンシミュレート）
    pub simulation_mode: bool,
    /// フラッシュローン手数料率（bps）
    pub flash_loan_fee_bps: u32,
    /// ガスバッファ倍率
    pub gas_buffer_multiplier: Decimal,
    /// スリッページバッファ（bps）
    pub slippage_buffer_bps: u32,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct ObservabilityConfig {
    /// ログレベル
    pub log_level: String,
    /// JSON ログ出力
    pub json_logs: bool,
    /// メトリクスポート（None なら無効）
    pub metrics_port: Option<u16>,
}

impl Default for BotConfig {
    fn default() -> Self {
        Self {
            rpc: RpcConfig {
                fullnode_url: "https://fullnode.mainnet.aptoslabs.com/v1".to_string(),
                timeout_secs: 10,
                max_concurrent_requests: 10,
            },
            indexer: IndexerConfig {
                graphql_url: "https://indexer.mainnet.aptoslabs.com/v1/graphql".to_string(),
                api_key: None,
                timeout_secs: 15,
            },
            polling: PollingConfig {
                poll_interval_secs: 30,
                revalidation_interval_secs: 5,
                stale_data_threshold_secs: 60,
            },
            thresholds: ThresholdConfig {
                hf_watch: Decimal::new(110, 2),              // 1.10
                hf_execute: Decimal::new(100, 2),            // 1.00
                min_expected_profit_usd: Decimal::new(10, 0), // $10
            },
            retry: RetryConfig {
                max_retries: 3,
                initial_backoff_secs: 2,
                max_backoff_secs: 30,
            },
            cooldown: CooldownConfig {
                per_user_cooldown_secs: 60,
                failure_cooldown_secs: 120,
            },
            assets: AssetFilterConfig {
                whitelist: HashSet::new(),
                blacklist: HashSet::new(),
            },
            execution: ExecutionConfig {
                max_concurrent_executions: 3,
                dry_run: true,         // デフォルト: ドライランモード
                simulation_mode: false,
                flash_loan_fee_bps: 9, // 0.09%
                gas_buffer_multiplier: Decimal::new(120, 2), // 1.20x
                slippage_buffer_bps: 50, // 0.5%
            },
            observability: ObservabilityConfig {
                log_level: "info".to_string(),
                json_logs: false,
                metrics_port: None,
            },
            onchain: OnchainConfig::default(),
            signer: SignerConfig::default(),
        }
    }
}

impl BotConfig {
    /// ファイルパスまたはデフォルトから設定を読み込む
    pub fn load(config_path: Option<PathBuf>) -> Result<Self> {
        let mut builder = config::Config::builder()
            .add_source(config::File::from_str(
                &serde_yaml::to_string(&Self::default())
                    .context("デフォルト設定のシリアライズ失敗")?,
                config::FileFormat::Yaml,
            ));

        if let Some(path) = config_path {
            builder = builder.add_source(
                config::File::from(path.clone())
                    .required(true)
            );
            tracing::info!(path = %path.display(), "設定ファイルを読み込みます");
        }

        // 環境変数オーバーライド（プレフィックス: BOT__）
        // 例: BOT__SIGNER__PRIVATE_KEY_HEX=0x... で秘密鍵を安全に注入できる
        builder = builder.add_source(
            config::Environment::with_prefix("BOT")
                .separator("__")
                .try_parsing(true),
        );

        let cfg: BotConfig = builder
            .build()
            .context("設定ビルド失敗")?
            .try_deserialize()
            .context("設定デシリアライズ失敗")?;

        cfg.validate().context("設定バリデーション失敗")?;
        Ok(cfg)
    }

    /// 設定値のバリデーション
    pub fn validate(&self) -> Result<()> {
        if self.thresholds.hf_watch <= self.thresholds.hf_execute {
            anyhow::bail!(
                "hf_watch ({}) は hf_execute ({}) より大きい必要があります",
                self.thresholds.hf_watch,
                self.thresholds.hf_execute
            );
        }
        if self.polling.poll_interval_secs == 0 {
            anyhow::bail!("poll_interval_secs は 0 より大きい必要があります");
        }
        if self.execution.max_concurrent_executions == 0 {
            anyhow::bail!("max_concurrent_executions は 0 より大きい必要があります");
        }
        // dry_run=false の場合は signer と onchain アドレスが必須
        if !self.execution.dry_run {
            if self.signer.account_address.is_empty() {
                anyhow::bail!("dry_run=false の場合、signer.account_address が必要です");
            }
            if self.signer.private_key_hex.is_empty() {
                anyhow::bail!(
                    "dry_run=false の場合、signer.private_key_hex が必要です \
                     (環境変数 BOT__SIGNER__PRIVATE_KEY_HEX 推奨)"
                );
            }
            if self.onchain.module_address.is_empty() {
                anyhow::bail!("dry_run=false の場合、onchain.module_address が必要です");
            }
            if self.onchain.aave_pool_address.is_empty() {
                anyhow::bail!("dry_run=false の場合、onchain.aave_pool_address が必要です");
            }
            if self.onchain.oracle_address.is_empty() {
                anyhow::bail!("dry_run=false の場合、onchain.oracle_address が必要です");
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn デフォルト設定はバリデーションを通過する() {
        let cfg = BotConfig::default();
        assert!(cfg.validate().is_ok());
    }

    #[test]
    fn hf閾値が逆転していると失敗する() {
        let mut cfg = BotConfig::default();
        cfg.thresholds.hf_watch = Decimal::new(95, 2);
        cfg.thresholds.hf_execute = Decimal::new(100, 2);
        assert!(cfg.validate().is_err());
    }

    #[test]
    fn dry_run_false_で署名者未設定なら失敗する() {
        let mut cfg = BotConfig::default();
        cfg.execution.dry_run = false;
        // signer / onchain は空のまま
        assert!(cfg.validate().is_err());
    }
}
