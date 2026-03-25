/// Aave View アダプター
/// Aave on Aptos の View 関数経由でアカウントデータを取得

use anyhow::Result;
use async_trait::async_trait;
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

use crate::domain::{AptosAddress, AssetType, RAY};

/// Aave から返るアカウントデータ（View 関数の戻り値）
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AaveAccountData {
    pub total_collateral_base: u128,
    pub total_debt_base: u128,
    pub available_borrow_base: u128,
    pub current_liquidation_threshold: u32,
    pub ltv: u32,
    /// ヘルスファクター（ray = 1e27 単位）
    pub health_factor_ray: u128,
}

/// Aave リザーブデータ
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AaveReserveData {
    pub asset_type: AssetType,
    pub unbacked: u128,
    pub accrued_to_treasury_scaled: u128,
    pub total_a_token: u128,
    pub total_stable_debt: u128,
    pub total_variable_debt: u128,
    pub liquidity_rate: u128,
    pub variable_borrow_rate: u128,
    pub stable_borrow_rate: u128,
    pub average_stable_borrow_rate: u128,
    pub liquidity_index: u128,
    pub variable_borrow_index: u128,
    pub last_update_timestamp: u64,
}

/// Aave ユーザーリザーブデータ
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AaveUserReserveData {
    pub asset_type: AssetType,
    pub current_a_token_balance: u128,
    pub current_stable_debt: u128,
    pub current_variable_debt: u128,
    pub principal_stable_debt: u128,
    pub scaled_variable_debt: u128,
    pub stable_borrow_rate: u128,
    pub liquidity_rate: u128,
    pub stable_rate_last_updated: u64,
    pub use_as_collateral: bool,
}

/// Aave View アダプタートレイト
#[async_trait]
pub trait AaveViewPort: Send + Sync {
    /// アカウントの集計データを取得（HF 含む）
    async fn get_account_data(&self, user: &AptosAddress) -> Result<AaveAccountData>;

    /// ユーザーのリザーブ別データを取得
    async fn get_user_reserve_data(
        &self,
        user: &AptosAddress,
        asset: &AssetType,
    ) -> Result<AaveUserReserveData>;

    /// 全リザーブの設定データを取得
    async fn get_reserve_data(&self, asset: &AssetType) -> Result<AaveReserveData>;

    /// アクティブなリザーブ一覧を取得
    async fn get_reserves_list(&self) -> Result<Vec<AssetType>>;

    /// リザーブの設定（清算パラメータ等）を取得
    async fn get_reserve_config(&self, asset: &AssetType) -> Result<ReserveConfig>;
}

/// リザーブ設定
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReserveConfig {
    pub asset_type: AssetType,
    pub ltv_bps: u32,
    pub liquidation_threshold_bps: u32,
    pub liquidation_bonus_bps: u32,
    pub decimals: u8,
    pub active: bool,
    pub frozen: bool,
    pub paused: bool,
    pub borrowing_enabled: bool,
    pub stable_rate_borrowing_enabled: bool,
    pub asset_type_id: u8,
}

/// Aave View アダプター実装
pub struct AaveViewAdapter {
    fullnode: std::sync::Arc<dyn crate::adapters::fullnode::FullnodePort>,
    /// Aave プールアドレス（設定から）
    pool_address: String,
}

impl AaveViewAdapter {
    pub fn new(
        fullnode: std::sync::Arc<dyn crate::adapters::fullnode::FullnodePort>,
        pool_address: String,
    ) -> Self {
        Self {
            fullnode,
            pool_address,
        }
    }

    #[allow(dead_code)]
    fn ray_to_decimal(ray_value: u128) -> Decimal {
        // RAY = 1e27、Decimal に変換
        Decimal::from(ray_value) / Decimal::from(RAY)
    }
}

#[async_trait]
impl AaveViewPort for AaveViewAdapter {
    async fn get_account_data(&self, user: &AptosAddress) -> Result<AaveAccountData> {
        let function = format!("{}::pool::get_user_account_data", self.pool_address);
        let result = self
            .fullnode
            .view_function(&function, vec![], vec![serde_json::json!(user)])
            .await?;

        // NOTE: 実際の戻り値フォーマットに合わせて調整が必要
        if result.len() < 6 {
            anyhow::bail!("get_user_account_data の戻り値が不足: {:?}", result);
        }

        let parse_u128 = |v: &serde_json::Value| -> Result<u128> {
            v.as_str()
                .ok_or_else(|| anyhow::anyhow!("u128 文字列変換失敗: {:?}", v))?
                .parse::<u128>()
                .map_err(|e| anyhow::anyhow!("u128 パース失敗: {}", e))
        };

        Ok(AaveAccountData {
            total_collateral_base: parse_u128(&result[0])?,
            total_debt_base: parse_u128(&result[1])?,
            available_borrow_base: parse_u128(&result[2])?,
            current_liquidation_threshold: result[3].as_u64().unwrap_or(0) as u32,
            ltv: result[4].as_u64().unwrap_or(0) as u32,
            health_factor_ray: parse_u128(&result[5])?,
        })
    }

    async fn get_user_reserve_data(
        &self,
        user: &AptosAddress,
        asset: &AssetType,
    ) -> Result<AaveUserReserveData> {
        let function = format!("{}::pool::get_user_reserve_data", self.pool_address);
        let result = self
            .fullnode
            .view_function(
                &function,
                vec![asset.clone()],
                vec![serde_json::json!(user)],
            )
            .await?;

        tracing::debug!(
            user = %user,
            asset = %asset,
            "ユーザーリザーブデータ取得完了"
        );

        // TODO: 実際の ABI に合わせてパースロジックを実装
        // MVP では簡易的にデシリアライズ
        let data: AaveUserReserveData = serde_json::from_value(serde_json::json!({
            "asset_type": asset,
            "current_a_token_balance": result.get(0).and_then(|v| v.as_str()).unwrap_or("0"),
            "current_stable_debt": result.get(1).and_then(|v| v.as_str()).unwrap_or("0"),
            "current_variable_debt": result.get(2).and_then(|v| v.as_str()).unwrap_or("0"),
            "principal_stable_debt": result.get(3).and_then(|v| v.as_str()).unwrap_or("0"),
            "scaled_variable_debt": result.get(4).and_then(|v| v.as_str()).unwrap_or("0"),
            "stable_borrow_rate": result.get(5).and_then(|v| v.as_str()).unwrap_or("0"),
            "liquidity_rate": result.get(6).and_then(|v| v.as_str()).unwrap_or("0"),
            "stable_rate_last_updated": result.get(7).and_then(|v| v.as_u64()).unwrap_or(0),
            "use_as_collateral": result.get(8).and_then(|v| v.as_bool()).unwrap_or(false),
        }))?;

        Ok(data)
    }

    async fn get_reserve_data(&self, asset: &AssetType) -> Result<AaveReserveData> {
        let function = format!("{}::pool::get_reserve_data", self.pool_address);
        let _result = self
            .fullnode
            .view_function(&function, vec![asset.clone()], vec![])
            .await?;

        tracing::debug!(asset = %asset, "リザーブデータ取得完了");

        // TODO: 実際のフォーマットに合わせる
        Ok(AaveReserveData {
            asset_type: asset.clone(),
            unbacked: 0,
            accrued_to_treasury_scaled: 0,
            total_a_token: 0,
            total_stable_debt: 0,
            total_variable_debt: 0,
            liquidity_rate: 0,
            variable_borrow_rate: 0,
            stable_borrow_rate: 0,
            average_stable_borrow_rate: 0,
            liquidity_index: RAY,
            variable_borrow_index: RAY,
            last_update_timestamp: 0,
        })
    }

    async fn get_reserves_list(&self) -> Result<Vec<AssetType>> {
        let function = format!("{}::pool::get_reserves_list", self.pool_address);
        let result = self
            .fullnode
            .view_function(&function, vec![], vec![])
            .await?;

        let list: Vec<AssetType> = result
            .into_iter()
            .filter_map(|v| v.as_str().map(|s| s.to_string()))
            .collect();

        Ok(list)
    }

    async fn get_reserve_config(&self, asset: &AssetType) -> Result<ReserveConfig> {
        let function = format!("{}::pool::get_reserve_configuration_data", self.pool_address);
        let result = self
            .fullnode
            .view_function(&function, vec![asset.clone()], vec![])
            .await?;

        // TODO: 実際の ABI に合わせる
        Ok(ReserveConfig {
            asset_type: asset.clone(),
            ltv_bps: result.get(0).and_then(|v| v.as_u64()).unwrap_or(0) as u32,
            liquidation_threshold_bps: result.get(1).and_then(|v| v.as_u64()).unwrap_or(0) as u32,
            liquidation_bonus_bps: result.get(2).and_then(|v| v.as_u64()).unwrap_or(0) as u32,
            decimals: result.get(3).and_then(|v| v.as_u64()).unwrap_or(8) as u8,
            active: result.get(4).and_then(|v| v.as_bool()).unwrap_or(false),
            frozen: result.get(5).and_then(|v| v.as_bool()).unwrap_or(false),
            paused: result.get(6).and_then(|v| v.as_bool()).unwrap_or(false),
            borrowing_enabled: result.get(7).and_then(|v| v.as_bool()).unwrap_or(false),
            stable_rate_borrowing_enabled: false,
            asset_type_id: 0,
        })
    }
}

/// モック Aave View アダプター（テスト用）
pub struct MockAaveViewAdapter {
    pub account_data: std::collections::HashMap<AptosAddress, AaveAccountData>,
    pub reserves: Vec<AssetType>,
    pub reserve_configs: std::collections::HashMap<AssetType, ReserveConfig>,
}

impl MockAaveViewAdapter {
    pub fn new() -> Self {
        Self {
            account_data: std::collections::HashMap::new(),
            reserves: vec![],
            reserve_configs: std::collections::HashMap::new(),
        }
    }

    pub fn with_account_data(mut self, user: AptosAddress, data: AaveAccountData) -> Self {
        self.account_data.insert(user, data);
        self
    }

    pub fn with_reserve(mut self, asset: AssetType, config: ReserveConfig) -> Self {
        self.reserves.push(asset.clone());
        self.reserve_configs.insert(asset, config);
        self
    }
}

#[async_trait]
impl AaveViewPort for MockAaveViewAdapter {
    async fn get_account_data(&self, user: &AptosAddress) -> Result<AaveAccountData> {
        self.account_data
            .get(user)
            .cloned()
            .ok_or_else(|| anyhow::anyhow!("ユーザーデータなし: {}", user))
    }

    async fn get_user_reserve_data(
        &self,
        _user: &AptosAddress,
        asset: &AssetType,
    ) -> Result<AaveUserReserveData> {
        Ok(AaveUserReserveData {
            asset_type: asset.clone(),
            current_a_token_balance: 0,
            current_stable_debt: 0,
            current_variable_debt: 0,
            principal_stable_debt: 0,
            scaled_variable_debt: 0,
            stable_borrow_rate: 0,
            liquidity_rate: 0,
            stable_rate_last_updated: 0,
            use_as_collateral: false,
        })
    }

    async fn get_reserve_data(&self, asset: &AssetType) -> Result<AaveReserveData> {
        Ok(AaveReserveData {
            asset_type: asset.clone(),
            unbacked: 0,
            accrued_to_treasury_scaled: 0,
            total_a_token: 0,
            total_stable_debt: 0,
            total_variable_debt: 0,
            liquidity_rate: 0,
            variable_borrow_rate: 0,
            stable_borrow_rate: 0,
            average_stable_borrow_rate: 0,
            liquidity_index: RAY,
            variable_borrow_index: RAY,
            last_update_timestamp: 0,
        })
    }

    async fn get_reserves_list(&self) -> Result<Vec<AssetType>> {
        Ok(self.reserves.clone())
    }

    async fn get_reserve_config(&self, asset: &AssetType) -> Result<ReserveConfig> {
        self.reserve_configs
            .get(asset)
            .cloned()
            .ok_or_else(|| anyhow::anyhow!("リザーブ設定なし: {}", asset))
    }
}
