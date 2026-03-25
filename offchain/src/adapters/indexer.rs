/// Aptos インデクサー GraphQL アダプター
/// 候補ユーザーの発見に使用

use anyhow::Result;
use async_trait::async_trait;
use serde::{Deserialize, Serialize};

use crate::domain::AptosAddress;

/// インデクサーから取得するユーザー情報
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IndexedUser {
    pub address: AptosAddress,
    /// 最終アクティビティのタイムスタンプ
    pub last_active_at: Option<chrono::DateTime<chrono::Utc>>,
    /// 借入があるか（インデクサーの集計値）
    pub has_debt: bool,
}

/// インデクサークエリパラメータ
#[derive(Debug, Clone)]
pub struct UserQueryParams {
    /// 最大取得件数
    pub limit: u32,
    /// オフセット（ページネーション）
    pub offset: u32,
    /// 借入ありのみ
    pub only_with_debt: bool,
}

impl Default for UserQueryParams {
    fn default() -> Self {
        Self {
            limit: 100,
            offset: 0,
            only_with_debt: true,
        }
    }
}

/// インデクサーポートトレイト
#[async_trait]
pub trait IndexerPort: Send + Sync {
    /// Aave ポジションを持つユーザー一覧を取得
    async fn get_aave_users(&self, params: UserQueryParams) -> Result<Vec<IndexedUser>>;

    /// 特定アドレスが Aave ユーザーか確認
    async fn is_aave_user(&self, address: &AptosAddress) -> Result<bool>;

    /// 直近でイベントを発生させたユーザーを取得（将来拡張）
    async fn get_recent_active_users(
        &self,
        since_secs: u64,
    ) -> Result<Vec<IndexedUser>>;
}

/// インデクサーアダプター（GraphQL HTTP 実装）
pub struct IndexerAdapter {
    client: reqwest::Client,
    graphql_url: String,
    api_key: Option<String>,
}

impl IndexerAdapter {
    pub fn new(
        graphql_url: String,
        api_key: Option<String>,
        timeout_secs: u64,
    ) -> Result<Self> {
        let client = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(timeout_secs))
            .build()?;
        Ok(Self {
            client,
            graphql_url,
            api_key,
        })
    }

    async fn execute_graphql(
        &self,
        query: &str,
        variables: serde_json::Value,
    ) -> Result<serde_json::Value> {
        let mut request = self.client.post(&self.graphql_url).json(&serde_json::json!({
            "query": query,
            "variables": variables,
        }));

        if let Some(key) = &self.api_key {
            request = request.header("Authorization", format!("Bearer {}", key));
        }

        let resp = request.send().await?.error_for_status()?;
        let data: serde_json::Value = resp.json().await?;

        if let Some(errors) = data.get("errors") {
            anyhow::bail!("GraphQL エラー: {}", errors);
        }

        Ok(data["data"].clone())
    }
}

/// Aave on Aptos のポジションクエリ
/// NOTE: 実際のスキーマに合わせて修正が必要
const AAVE_USERS_QUERY: &str = r#"
query GetAaveUsers($limit: Int!, $offset: Int!) {
  aave_user_positions(
    limit: $limit
    offset: $offset
    where: { total_debt_usd: { _gt: "0" } }
  ) {
    user_address
    total_debt_usd
    last_updated_at
  }
}
"#;

#[async_trait]
impl IndexerPort for IndexerAdapter {
    async fn get_aave_users(&self, params: UserQueryParams) -> Result<Vec<IndexedUser>> {
        let data = self
            .execute_graphql(
                AAVE_USERS_QUERY,
                serde_json::json!({
                    "limit": params.limit,
                    "offset": params.offset,
                }),
            )
            .await?;

        let users = data["aave_user_positions"]
            .as_array()
            .ok_or_else(|| anyhow::anyhow!("aave_user_positions フィールドなし"))?
            .iter()
            .map(|u| {
                let address = u["user_address"]
                    .as_str()
                    .unwrap_or("")
                    .to_string();
                let has_debt = u["total_debt_usd"]
                    .as_str()
                    .and_then(|s| s.parse::<f64>().ok())
                    .map(|v| v > 0.0)
                    .unwrap_or(false);
                IndexedUser {
                    address,
                    last_active_at: None, // TODO: タイムスタンプパース
                    has_debt,
                }
            })
            .collect();

        Ok(users)
    }

    async fn is_aave_user(&self, address: &AptosAddress) -> Result<bool> {
        let query = r#"
query IsAaveUser($address: String!) {
  aave_user_positions(
    where: { user_address: { _eq: $address } }
    limit: 1
  ) {
    user_address
  }
}
"#;
        let data = self
            .execute_graphql(
                query,
                serde_json::json!({ "address": address }),
            )
            .await?;

        Ok(!data["aave_user_positions"]
            .as_array()
            .map(|a| a.is_empty())
            .unwrap_or(true))
    }

    async fn get_recent_active_users(
        &self,
        _since_secs: u64,
    ) -> Result<Vec<IndexedUser>> {
        // TODO: イベント駆動の実装（将来拡張）
        tracing::debug!("get_recent_active_users は未実装（将来拡張）");
        Ok(vec![])
    }
}

/// モック実装（テスト用）
pub struct MockIndexerAdapter {
    pub users: Vec<IndexedUser>,
}

impl MockIndexerAdapter {
    pub fn new(users: Vec<IndexedUser>) -> Self {
        Self { users }
    }
}

#[async_trait]
impl IndexerPort for MockIndexerAdapter {
    async fn get_aave_users(&self, params: UserQueryParams) -> Result<Vec<IndexedUser>> {
        let start = params.offset as usize;
        let end = (start + params.limit as usize).min(self.users.len());
        Ok(self.users[start..end].to_vec())
    }

    async fn is_aave_user(&self, address: &AptosAddress) -> Result<bool> {
        Ok(self.users.iter().any(|u| &u.address == address))
    }

    async fn get_recent_active_users(&self, _since_secs: u64) -> Result<Vec<IndexedUser>> {
        Ok(self.users.clone())
    }
}
