/// Aptos フルノード REST アダプター
/// アカウントデータ・リソースの取得

use anyhow::Result;
use async_trait::async_trait;
use serde::{Deserialize, Serialize};

use crate::domain::AptosAddress;

/// フルノードから取得するアカウントリソース
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AccountResource {
    pub resource_type: String,
    pub data: serde_json::Value,
}

/// フルノード REST API トレイト
#[async_trait]
pub trait FullnodePort: Send + Sync {
    /// アカウントの特定リソースを取得
    async fn get_account_resource(
        &self,
        address: &AptosAddress,
        resource_type: &str,
    ) -> Result<Option<AccountResource>>;

    /// アカウントの全リソースを取得
    async fn get_account_resources(
        &self,
        address: &AptosAddress,
    ) -> Result<Vec<AccountResource>>;

    /// 現在のチェーンの ledger バージョンを取得
    async fn get_ledger_version(&self) -> Result<u64>;

    /// View 関数を呼び出す
    async fn view_function(
        &self,
        function: &str,
        type_args: Vec<String>,
        args: Vec<serde_json::Value>,
    ) -> Result<Vec<serde_json::Value>>;
}

/// フルノードアダプター（HTTP 実装）
pub struct FullnodeAdapter {
    client: reqwest::Client,
    base_url: String,
}

impl FullnodeAdapter {
    pub fn new(base_url: String, timeout_secs: u64) -> Result<Self> {
        let client = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(timeout_secs))
            .build()?;
        Ok(Self { client, base_url })
    }
}

#[async_trait]
impl FullnodePort for FullnodeAdapter {
    async fn get_account_resource(
        &self,
        address: &AptosAddress,
        resource_type: &str,
    ) -> Result<Option<AccountResource>> {
        let url = format!(
            "{}/accounts/{}/resource/{}",
            self.base_url,
            address,
            urlencoding::encode(resource_type)
        );

        let resp = self.client.get(&url).send().await?;

        if resp.status() == reqwest::StatusCode::NOT_FOUND {
            return Ok(None);
        }

        let resp = resp.error_for_status()?;
        let resource: serde_json::Value = resp.json().await?;

        Ok(Some(AccountResource {
            resource_type: resource_type.to_string(),
            data: resource["data"].clone(),
        }))
    }

    async fn get_account_resources(
        &self,
        address: &AptosAddress,
    ) -> Result<Vec<AccountResource>> {
        let url = format!("{}/accounts/{}/resources", self.base_url, address);
        let resp = self.client.get(&url).send().await?.error_for_status()?;
        let resources: Vec<serde_json::Value> = resp.json().await?;

        Ok(resources
            .into_iter()
            .map(|r| AccountResource {
                resource_type: r["type"].as_str().unwrap_or("").to_string(),
                data: r["data"].clone(),
            })
            .collect())
    }

    async fn get_ledger_version(&self) -> Result<u64> {
        let url = format!("{}/", self.base_url);
        let resp = self.client.get(&url).send().await?.error_for_status()?;
        let info: serde_json::Value = resp.json().await?;
        let version = info["ledger_version"]
            .as_str()
            .ok_or_else(|| anyhow::anyhow!("ledger_version フィールドなし"))?
            .parse::<u64>()?;
        Ok(version)
    }

    async fn view_function(
        &self,
        function: &str,
        type_args: Vec<String>,
        args: Vec<serde_json::Value>,
    ) -> Result<Vec<serde_json::Value>> {
        let url = format!("{}/view", self.base_url);
        let body = serde_json::json!({
            "function": function,
            "type_arguments": type_args,
            "arguments": args,
        });

        let resp = self
            .client
            .post(&url)
            .json(&body)
            .send()
            .await?
            .error_for_status()?;

        let result: Vec<serde_json::Value> = resp.json().await?;
        Ok(result)
    }
}

/// モック実装（テスト用）
pub struct MockFullnodeAdapter {
    pub resources: std::collections::HashMap<String, serde_json::Value>,
    pub ledger_version: u64,
}

impl MockFullnodeAdapter {
    pub fn new(ledger_version: u64) -> Self {
        Self {
            resources: std::collections::HashMap::new(),
            ledger_version,
        }
    }

    pub fn with_resource(mut self, resource_type: &str, data: serde_json::Value) -> Self {
        self.resources.insert(resource_type.to_string(), data);
        self
    }
}

#[async_trait]
impl FullnodePort for MockFullnodeAdapter {
    async fn get_account_resource(
        &self,
        _address: &AptosAddress,
        resource_type: &str,
    ) -> Result<Option<AccountResource>> {
        Ok(self.resources.get(resource_type).map(|data| AccountResource {
            resource_type: resource_type.to_string(),
            data: data.clone(),
        }))
    }

    async fn get_account_resources(
        &self,
        _address: &AptosAddress,
    ) -> Result<Vec<AccountResource>> {
        Ok(self
            .resources
            .iter()
            .map(|(k, v)| AccountResource {
                resource_type: k.clone(),
                data: v.clone(),
            })
            .collect())
    }

    async fn get_ledger_version(&self) -> Result<u64> {
        Ok(self.ledger_version)
    }

    async fn view_function(
        &self,
        _function: &str,
        _type_args: Vec<String>,
        _args: Vec<serde_json::Value>,
    ) -> Result<Vec<serde_json::Value>> {
        Ok(vec![])
    }
}

// URL エンコーディング（外部クレート不使用の簡易実装）
mod urlencoding {
    pub fn encode(s: &str) -> String {
        let mut encoded = String::new();
        for c in s.chars() {
            match c {
                'A'..='Z' | 'a'..='z' | '0'..='9' | '-' | '_' | '.' | '~' => {
                    encoded.push(c);
                }
                _ => {
                    for byte in c.to_string().as_bytes() {
                        encoded.push_str(&format!("%{:02X}", byte));
                    }
                }
            }
        }
        encoded
    }
}
