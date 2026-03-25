/// Aptos トランザクション送信者
///
/// ## 設計方針
/// - `DryRunSender`: ペイロードをログ出力するだけ。`execution.dry_run = true` 時に使用。
/// - `AptosSender` : 実際に Aptos フルノードへトランザクションを送信。`dry_run = false` 時に使用。
///
/// ## Aptos 送信フロー (AptosSender)
///   1. シーケンス番号取得  GET /accounts/{address}
///   2. ガス価格推定       GET /estimate_gas_price
///   3. BCS エンコード      POST /transactions/encode_submission → 署名バイト列
///   4. Ed25519 署名
///   5. TX 送信            POST /transactions
///   6. 確定待ち           GET /transactions/by_hash/{hash} (ポーリング)
///
/// ## オンチェーン ABI との対応
///   fun execute_liquidation(account, target_user, debt_asset, collateral_asset,
///                           debt_to_cover, use_flash_loan, flash_loan_asset,
///                           flash_loan_amount, dex_id, min_out, min_profit,
///                           deadline, swap_params)
///
///   args[0]  target_user: address
///   args[1]  debt_asset: address       (FA metadata)
///   args[2]  collateral_asset: address  (FA metadata)
///   args[3]  debt_to_cover: u256       (decimal string)
///   args[4]  use_flash_loan: bool
///   args[5]  flash_loan_asset: address
///   args[6]  flash_loan_amount: u256   (decimal string)
///   args[7]  dex_id: u8
///   args[8]  min_out: u256             (decimal string)
///   args[9]  min_profit: u256          (decimal string)
///   args[10] deadline: u64
///   args[11] swap_params: vector<u8>   (hex string "0x...")

use anyhow::{Context, Result};
use async_trait::async_trait;
use serde_json::json;

use crate::domain::{ExecutionPlan, FlashLoanDecision};
use crate::observability::logging::log_target;

// ── Payload builder ──────────────────────────────────────────────────────────

/// Aptos エントリ関数ペイロード（JSON 表現）
#[derive(Debug, Clone, serde::Serialize)]
pub struct AptosLiquidationPayload {
    /// エントリ関数フルパス: "<module_address>::executor::execute_liquidation"
    pub function: String,
    /// 型引数（execute_liquidation にジェネリクスはないため常に空）
    pub type_args: Vec<String>,
    /// 関数引数（ABI 順序、12 個）
    pub args: Vec<serde_json::Value>,
}

fn bytes_to_hex(bytes: &[u8]) -> String {
    format!("0x{}", bytes.iter().map(|b| format!("{:02x}", b)).collect::<String>())
}

/// `ExecutionPlan` から Aptos エントリ関数ペイロードを構築する
///
/// NOTE: ここが single source of truth。ペイロード構築は本関数のみで行う。
pub fn build_payload(plan: &ExecutionPlan, module_address: &str) -> AptosLiquidationPayload {
    let (use_flash_loan, flash_loan_asset, flash_loan_amount) = match &plan.flash_loan {
        FlashLoanDecision::Use { .. } => (true, plan.debt_asset.clone(), plan.repay_amount_raw),
        _ => (false, plan.debt_asset.clone(), 0u128),
    };

    AptosLiquidationPayload {
        function: format!("{}::executor::execute_liquidation", module_address),
        type_args: vec![],
        args: vec![
            json!(plan.user),                           // [0]  target_user: address
            json!(plan.debt_asset),                     // [1]  debt_asset: address (FA metadata)
            json!(plan.collateral_asset),               // [2]  collateral_asset: address (FA metadata)
            json!(plan.repay_amount_raw.to_string()),   // [3]  debt_to_cover: u256 (decimal string)
            json!(use_flash_loan),                      // [4]  use_flash_loan: bool
            json!(flash_loan_asset),                    // [5]  flash_loan_asset: address
            json!(flash_loan_amount.to_string()),       // [6]  flash_loan_amount: u256 (decimal string)
            json!(plan.dex_id),                         // [7]  dex_id: u8
            json!(plan.min_out.to_string()),            // [8]  min_out: u256 (decimal string)
            json!(plan.min_profit_raw.to_string()),     // [9]  min_profit: u256 (decimal string)
            json!(plan.deadline),                       // [10] deadline: u64
            json!(bytes_to_hex(&plan.swap_params)),     // [11] swap_params: vector<u8> (hex)
        ],
    }
}

/// ペイロードを JSON 文字列として返す（ログ・デバッグ用）
pub fn build_payload_json(plan: &ExecutionPlan, module_address: &str) -> String {
    let payload = build_payload(plan, module_address);
    serde_json::to_string_pretty(&payload).unwrap_or_else(|_| "<シリアライズ失敗>".to_string())
}

// ── SendResult ───────────────────────────────────────────────────────────────

/// 送信結果
#[derive(Debug, Clone)]
pub struct SendResult {
    pub tx_hash: String,
    pub success: bool,
    pub error_message: Option<String>,
    pub gas_used: Option<u64>,
    pub gas_cost_usd: Option<rust_decimal::Decimal>,
}

// ── SenderPort trait ─────────────────────────────────────────────────────────

#[async_trait]
pub trait SenderPort: Send + Sync {
    async fn send(&self, plan: &ExecutionPlan) -> Result<SendResult>;
    async fn simulate(&self, plan: &ExecutionPlan) -> Result<SendResult>;
    async fn get_balance_usd(&self) -> Result<rust_decimal::Decimal>;
}

// ── DryRunSender ─────────────────────────────────────────────────────────────

/// ドライラン送信者（実際には送信しない）
///
/// `execution.dry_run = true` の場合に使用する。
/// ペイロードをログ出力するだけでトランザクションを送信しない。
pub struct DryRunSender {
    module_address: String,
}

impl DryRunSender {
    pub fn new(module_address: String) -> Self {
        Self { module_address }
    }
}

#[async_trait]
impl SenderPort for DryRunSender {
    async fn send(&self, plan: &ExecutionPlan) -> Result<SendResult> {
        let payload_json = build_payload_json(plan, &self.module_address);
        tracing::info!(
            target: log_target::TX_SUBMISSION,
            plan_id = %plan.plan_id,
            user = %plan.user,
            debt_asset = %plan.debt_asset,
            collateral_asset = %plan.collateral_asset,
            repay_amount_raw = plan.repay_amount_raw,
            dex_id = plan.dex_id,
            min_out = plan.min_out,
            min_profit_usd = %plan.min_profit_usd,
            deadline = plan.deadline,
            net_profit_usd = %plan.profit_estimate.net_profit_usd,
            module_address = %self.module_address,
            payload = %payload_json,
            "【ドライラン】送信スキップ - actual TX not sent"
        );
        Ok(SendResult {
            tx_hash: format!("dryrun-{}", plan.plan_id),
            success: true,
            error_message: None,
            gas_used: None,
            gas_cost_usd: None,
        })
    }

    async fn simulate(&self, plan: &ExecutionPlan) -> Result<SendResult> {
        tracing::info!(
            plan_id = %plan.plan_id,
            "【ドライラン】シミュレーションスキップ"
        );
        Ok(SendResult {
            tx_hash: format!("sim-{}", plan.plan_id),
            success: true,
            error_message: None,
            gas_used: Some(2000),
            gas_cost_usd: Some(rust_decimal::Decimal::new(1, 0)),
        })
    }

    async fn get_balance_usd(&self) -> Result<rust_decimal::Decimal> {
        Ok(rust_decimal::Decimal::new(1_000_000, 0))
    }
}

// ── AptosSender ───────────────────────────────────────────────────────────────

/// Aptos トランザクション送信者（本番用）
///
/// Aptos REST API 経由でエントリ関数を呼び出す。
/// `execution.dry_run = false` の場合に使用する。
///
/// ## 秘密鍵の扱い
/// `private_key_hex` は 32 バイトの Ed25519 シードを Hex エンコードしたもの。
/// 環境変数 `BOT__SIGNER__PRIVATE_KEY_HEX` で注入することを推奨する。
pub struct AptosSender {
    client: reqwest::Client,
    /// フルノード URL（/v1 込み: "https://fullnode.mainnet.aptoslabs.com/v1"）
    fullnode_url: String,
    /// operator アカウントアドレス
    account_address: String,
    /// Ed25519 署名鍵
    signing_key: ed25519_dalek::SigningKey,
    /// デプロイ済みモジュールアドレス
    module_address: String,
    /// 最大ガス量
    max_gas_amount: u64,
    /// 固定ガス単価（None = チェーンから都度取得）
    gas_unit_price: Option<u64>,
    /// TX 有効期限オフセット（秒）
    tx_expiry_secs: u64,
}

impl AptosSender {
    /// 新しい AptosSender を作成する。
    ///
    /// `private_key_hex`: 0x プレフィックスあり/なし両方対応。
    pub fn new(
        fullnode_url: String,
        timeout_secs: u64,
        account_address: String,
        private_key_hex: &str,
        module_address: String,
        max_gas_amount: u64,
        gas_unit_price: Option<u64>,
        tx_expiry_secs: u64,
    ) -> Result<Self> {
        let client = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(timeout_secs))
            .build()
            .context("HTTP クライアント生成失敗")?;

        let hex_str = private_key_hex.trim_start_matches("0x");
        let key_bytes_vec =
            hex::decode(hex_str).context("秘密鍵 Hex デコード失敗（64 文字の Hex 文字列を指定）")?;
        if key_bytes_vec.len() != 32 {
            anyhow::bail!(
                "秘密鍵は 32 バイト (64 Hex 文字) 必要です（実際: {} バイト）",
                key_bytes_vec.len()
            );
        }
        let mut key_bytes = [0u8; 32];
        key_bytes.copy_from_slice(&key_bytes_vec);
        let signing_key = ed25519_dalek::SigningKey::from_bytes(&key_bytes);

        Ok(Self {
            client,
            fullnode_url,
            account_address,
            signing_key,
            module_address,
            max_gas_amount,
            gas_unit_price,
            tx_expiry_secs,
        })
    }

    /// アカウントのシーケンス番号を取得
    async fn get_sequence_number(&self) -> Result<u64> {
        let url = format!("{}/accounts/{}", self.fullnode_url, self.account_address);
        let resp = self
            .client
            .get(&url)
            .send()
            .await
            .context("アカウント情報取得 HTTP 失敗")?
            .error_for_status()
            .context("アカウント情報取得 HTTP ステータスエラー")?;
        let data: serde_json::Value = resp.json().await.context("アカウント情報 JSON パース失敗")?;
        let seq = data["sequence_number"]
            .as_str()
            .ok_or_else(|| anyhow::anyhow!("sequence_number フィールドなし: {:?}", data))?
            .parse::<u64>()
            .context("sequence_number パース失敗")?;
        Ok(seq)
    }

    /// ガス単価を取得（設定値がある場合はそちらを優先）
    async fn get_gas_price(&self) -> Result<u64> {
        if let Some(price) = self.gas_unit_price {
            return Ok(price);
        }
        let url = format!("{}/estimate_gas_price", self.fullnode_url);
        let resp = self
            .client
            .get(&url)
            .send()
            .await
            .context("ガス価格推定 HTTP 失敗")?
            .error_for_status()
            .context("ガス価格推定 HTTP ステータスエラー")?;
        let data: serde_json::Value =
            resp.json().await.context("ガス価格推定 JSON パース失敗")?;
        let price = data["gas_estimate"]
            .as_u64()
            .ok_or_else(|| anyhow::anyhow!("gas_estimate フィールドなし: {:?}", data))?;
        Ok(price.max(100)) // 最低 100 octa
    }

    /// TX ボディを BCS エンコードして署名用バイト列を取得
    async fn encode_submission(&self, tx: &serde_json::Value) -> Result<Vec<u8>> {
        let url = format!("{}/transactions/encode_submission", self.fullnode_url);
        let resp = self
            .client
            .post(&url)
            .json(tx)
            .send()
            .await
            .context("encode_submission HTTP 失敗")?
            .error_for_status()
            .context("encode_submission HTTP ステータスエラー")?;
        // レスポンスは "0x..." の JSON 文字列
        let hex_str: String = resp.json().await.context("encode_submission JSON パース失敗")?;
        let trimmed = hex_str.trim_start_matches("0x");
        hex::decode(trimmed).context("encode_submission Hex デコード失敗")
    }

    /// 署名済み TX を送信してハッシュを返す
    async fn submit_transaction(&self, signed_tx: &serde_json::Value) -> Result<String> {
        let url = format!("{}/transactions", self.fullnode_url);
        let resp = self.client.post(&url).json(signed_tx).send().await.context("TX 送信 HTTP 失敗")?;
        let status = resp.status();
        let body: serde_json::Value = resp.json().await.context("TX 送信レスポンス JSON パース失敗")?;
        if !status.is_success() {
            anyhow::bail!(
                "TX 送信失敗 (HTTP {}): {}",
                status,
                body
            );
        }
        body["hash"]
            .as_str()
            .map(|s| s.to_string())
            .ok_or_else(|| anyhow::anyhow!("TX ハッシュなし: {:?}", body))
    }

    /// TX が確定するまでポーリング待機（最大 60 秒）
    async fn wait_for_transaction(&self, hash: &str) -> Result<(bool, Option<u64>)> {
        let url = format!("{}/transactions/by_hash/{}", self.fullnode_url, hash);
        for attempt in 0..60 {
            tokio::time::sleep(std::time::Duration::from_secs(1)).await;
            let resp = match self.client.get(&url).send().await {
                Ok(r) => r,
                Err(e) => {
                    tracing::debug!(attempt = attempt, error = %e, "TX 確認ポーリング中エラー（リトライ）");
                    continue;
                }
            };
            if !resp.status().is_success() {
                continue;
            }
            let data: serde_json::Value = match resp.json().await {
                Ok(d) => d,
                Err(_) => continue,
            };
            let tx_type = data["type"].as_str().unwrap_or("");
            if tx_type != "pending_transaction" {
                let success = data["success"].as_bool().unwrap_or(false);
                let gas_used = data["gas_used"].as_str().and_then(|s| s.parse::<u64>().ok());
                return Ok((success, gas_used));
            }
        }
        anyhow::bail!("TX 確認タイムアウト（60 秒）: {}", hash)
    }
}

#[async_trait]
impl SenderPort for AptosSender {
    async fn send(&self, plan: &ExecutionPlan) -> Result<SendResult> {
        // ── ① シーケンス番号 + ガス価格取得 ──────────────────────────────
        let sequence_number = self
            .get_sequence_number()
            .await
            .context("シーケンス番号取得失敗")?;
        let gas_price = self.get_gas_price().await.context("ガス価格取得失敗")?;
        let expiry_ts = chrono::Utc::now().timestamp() as u64 + self.tx_expiry_secs;

        // ── ② エントリ関数ペイロード構築 ────────────────────────────────
        let payload = build_payload(plan, &self.module_address);
        let tx_body = json!({
            "sender": self.account_address,
            "sequence_number": sequence_number.to_string(),
            "max_gas_amount": self.max_gas_amount.to_string(),
            "gas_unit_price": gas_price.to_string(),
            "expiration_timestamp_secs": expiry_ts.to_string(),
            "payload": {
                "type": "entry_function_payload",
                "function": payload.function,
                "type_arguments": payload.type_args,
                "arguments": payload.args,
            }
        });

        tracing::info!(
            target: log_target::TX_SUBMISSION,
            plan_id = %plan.plan_id,
            user = %plan.user,
            debt_asset = %plan.debt_asset,
            collateral_asset = %plan.collateral_asset,
            repay_amount_raw = plan.repay_amount_raw,
            net_profit_usd = %plan.profit_estimate.net_profit_usd,
            sequence_number = sequence_number,
            gas_price = gas_price,
            "TX 送信開始"
        );

        // ── ③ BCS エンコード → 署名用バイト列 ──────────────────────────
        let signing_bytes = self
            .encode_submission(&tx_body)
            .await
            .context("TX BCS エンコード失敗")?;

        // ── ④ Ed25519 署名 ──────────────────────────────────────────────
        use ed25519_dalek::Signer;
        let signature = self.signing_key.sign(&signing_bytes);
        let verifying_key = self.signing_key.verifying_key();

        let mut signed_tx = tx_body;
        signed_tx["signature"] = json!({
            "type": "ed25519_signature",
            "public_key": format!("0x{}", hex::encode(verifying_key.to_bytes())),
            "signature": format!("0x{}", hex::encode(signature.to_bytes())),
        });

        // ── ⑤ TX 送信 ──────────────────────────────────────────────────
        let tx_hash = self
            .submit_transaction(&signed_tx)
            .await
            .context("TX 送信失敗")?;

        tracing::info!(
            target: log_target::TX_SUBMISSION,
            plan_id = %plan.plan_id,
            tx_hash = %tx_hash,
            "TX 送信完了 - チェーン確定待ち"
        );

        // ── ⑥ 確定待ち ─────────────────────────────────────────────────
        let (success, gas_used) = self
            .wait_for_transaction(&tx_hash)
            .await
            .context("TX 確定待ち失敗")?;

        if success {
            tracing::info!(
                target: log_target::EXECUTION_RESULT,
                plan_id = %plan.plan_id,
                tx_hash = %tx_hash,
                gas_used = ?gas_used,
                net_profit_usd = %plan.profit_estimate.net_profit_usd,
                "TX 成功 - 清算完了"
            );
        } else {
            tracing::error!(
                target: log_target::ERROR,
                plan_id = %plan.plan_id,
                tx_hash = %tx_hash,
                "TX 失敗 - Move abort またはガス不足"
            );
        }

        Ok(SendResult {
            tx_hash,
            success,
            error_message: if success { None } else { Some("Move 実行失敗".to_string()) },
            gas_used,
            gas_cost_usd: None,
        })
    }

    async fn simulate(&self, plan: &ExecutionPlan) -> Result<SendResult> {
        // TODO: POST /transactions/simulate の実装（現在はペイロードログのみ）
        let payload_json = build_payload_json(plan, &self.module_address);
        tracing::info!(
            plan_id = %plan.plan_id,
            payload = %payload_json,
            "【シミュレーション】TX 内容確認（未送信）"
        );
        Ok(SendResult {
            tx_hash: format!("sim-{}", plan.plan_id),
            success: true,
            error_message: None,
            gas_used: Some(50_000),
            gas_cost_usd: None,
        })
    }

    async fn get_balance_usd(&self) -> Result<rust_decimal::Decimal> {
        Ok(rust_decimal::Decimal::ZERO)
    }
}
