/// オラクル / 価格アダプター
/// アセットの USD 価格を取得

use anyhow::Result;
use async_trait::async_trait;
use rust_decimal::Decimal;
use std::collections::HashMap;

use crate::domain::AssetType;

/// 価格データ
#[derive(Debug, Clone)]
pub struct PriceData {
    pub asset_type: AssetType,
    /// USD 価格
    pub price_usd: Decimal,
    /// 価格のデシマル精度
    pub decimals: u8,
    /// 価格取得時刻
    pub fetched_at: chrono::DateTime<chrono::Utc>,
}

/// オラクルポートトレイト
#[async_trait]
pub trait OraclePort: Send + Sync {
    /// 単一アセットの USD 価格を取得
    async fn get_price(&self, asset: &AssetType) -> Result<PriceData>;

    /// 複数アセットの価格を一括取得
    async fn get_prices(&self, assets: &[AssetType]) -> Result<HashMap<AssetType, PriceData>>;
}

/// オラクルアダプター（Aave の価格オラクルを使用）
pub struct OracleAdapter {
    fullnode: std::sync::Arc<dyn crate::adapters::fullnode::FullnodePort>,
    oracle_address: String,
}

impl OracleAdapter {
    pub fn new(
        fullnode: std::sync::Arc<dyn crate::adapters::fullnode::FullnodePort>,
        oracle_address: String,
    ) -> Self {
        Self {
            fullnode,
            oracle_address,
        }
    }
}

#[async_trait]
impl OraclePort for OracleAdapter {
    async fn get_price(&self, asset: &AssetType) -> Result<PriceData> {
        let function = format!("{}::oracle::get_asset_price", self.oracle_address);
        let result = self
            .fullnode
            .view_function(&function, vec![asset.clone()], vec![])
            .await?;

        let price_raw = result
            .first()
            .and_then(|v| v.as_str())
            .ok_or_else(|| anyhow::anyhow!("価格データなし"))?
            .parse::<u128>()?;

        // Aave のオラクルは通常 8 デシマルで USD 価格を返す
        let decimals: u8 = 8;
        let price_usd = Decimal::from(price_raw)
            / Decimal::from(10u128.pow(decimals as u32));

        tracing::debug!(
            asset = %asset,
            price_usd = %price_usd,
            "価格取得完了"
        );

        Ok(PriceData {
            asset_type: asset.clone(),
            price_usd,
            decimals,
            fetched_at: chrono::Utc::now(),
        })
    }

    async fn get_prices(&self, assets: &[AssetType]) -> Result<HashMap<AssetType, PriceData>> {
        let mut prices = HashMap::new();
        // TODO: バッチ取得の View 関数があれば利用
        for asset in assets {
            match self.get_price(asset).await {
                Ok(price) => {
                    prices.insert(asset.clone(), price);
                }
                Err(e) => {
                    tracing::warn!(
                        asset = %asset,
                        error = %e,
                        "価格取得失敗（スキップ）"
                    );
                }
            }
        }
        Ok(prices)
    }
}

/// モックオラクルアダプター（テスト用）
pub struct MockOracleAdapter {
    prices: HashMap<AssetType, Decimal>,
}

impl MockOracleAdapter {
    pub fn new() -> Self {
        Self {
            prices: HashMap::new(),
        }
    }

    pub fn with_price(mut self, asset: AssetType, price_usd: Decimal) -> Self {
        self.prices.insert(asset, price_usd);
        self
    }
}

#[async_trait]
impl OraclePort for MockOracleAdapter {
    async fn get_price(&self, asset: &AssetType) -> Result<PriceData> {
        let price_usd = self
            .prices
            .get(asset)
            .copied()
            .unwrap_or_else(|| Decimal::new(1, 0)); // デフォルト $1

        Ok(PriceData {
            asset_type: asset.clone(),
            price_usd,
            decimals: 8,
            fetched_at: chrono::Utc::now(),
        })
    }

    async fn get_prices(&self, assets: &[AssetType]) -> Result<HashMap<AssetType, PriceData>> {
        let mut result = HashMap::new();
        for asset in assets {
            result.insert(asset.clone(), self.get_price(asset).await?);
        }
        Ok(result)
    }
}
