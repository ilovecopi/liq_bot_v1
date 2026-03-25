/// スナップショットビルダー
/// ユーザーの詳細ポジションスナップショットを構築する

use anyhow::Result;
use chrono::Utc;
use rust_decimal::Decimal;
use std::sync::Arc;
use uuid::Uuid;

use crate::adapters::aave_view::AaveViewPort;
use crate::adapters::oracle::OraclePort;
use crate::domain::{
    AptosAddress, AssetType, ReserveSnapshot, UserPosition, UserReservePosition, RAY,
};

/// スナップショットビルダー
pub struct SnapshotBuilder {
    aave_view: Arc<dyn AaveViewPort>,
    oracle: Arc<dyn OraclePort>,
}

impl SnapshotBuilder {
    pub fn new(aave_view: Arc<dyn AaveViewPort>, oracle: Arc<dyn OraclePort>) -> Self {
        Self { aave_view, oracle }
    }

    /// ユーザーポジションのスナップショットを構築
    pub async fn build_user_position(
        &self,
        user: &AptosAddress,
    ) -> Result<UserPosition> {
        let start = std::time::Instant::now();

        // アカウントの集計データ取得（HF 含む）
        let account_data = self
            .aave_view
            .get_account_data(user)
            .await
            .map_err(|e| anyhow::anyhow!("アカウントデータ取得失敗 user={}: {}", user, e))?;

        // HF を ray から Decimal に変換
        let health_factor = if account_data.health_factor_ray == u128::MAX {
            // 借入なし → HF = 最大値（無限）
            Decimal::new(i64::MAX, 0)
        } else {
            Decimal::from(account_data.health_factor_ray) / Decimal::from(RAY)
        };

        // リザーブ一覧を取得
        let reserves_list = self.aave_view.get_reserves_list().await?;

        // 各リザーブのユーザーデータを取得
        let mut user_reserves = Vec::new();
        for asset in &reserves_list {
            let reserve_data = self
                .aave_view
                .get_user_reserve_data(user, asset)
                .await;

            match reserve_data {
                Ok(rd) => {
                    let price_data = self.oracle.get_price(asset).await;
                    let price_usd = price_data
                        .map(|p| p.price_usd)
                        .unwrap_or_else(|e| {
                            tracing::warn!(asset = %asset, error = %e, "価格取得失敗、0 を使用");
                            Decimal::ZERO
                        });

                    let decimals = self
                        .aave_view
                        .get_reserve_config(asset)
                        .await
                        .map(|c| c.decimals)
                        .unwrap_or(8);

                    let unit = Decimal::from(10u64.pow(decimals as u32));
                    let supplied = Decimal::from(rd.current_a_token_balance) / unit;
                    let stable_debt = Decimal::from(rd.current_stable_debt) / unit;
                    let variable_debt = Decimal::from(rd.current_variable_debt) / unit;

                    // 借入も供給もない場合はスキップ
                    if supplied == Decimal::ZERO
                        && stable_debt == Decimal::ZERO
                        && variable_debt == Decimal::ZERO
                    {
                        continue;
                    }

                    user_reserves.push(UserReservePosition {
                        asset_type: asset.clone(),
                        supplied_amount: supplied,
                        variable_debt_amount: variable_debt,
                        stable_debt_amount: stable_debt,
                        collateral_enabled: rd.use_as_collateral,
                        supplied_usd: supplied * price_usd,
                        debt_usd: (stable_debt + variable_debt) * price_usd,
                    });
                }
                Err(e) => {
                    tracing::debug!(
                        user = %user,
                        asset = %asset,
                        error = %e,
                        "リザーブデータ取得失敗（スキップ）"
                    );
                }
            }
        }

        let total_collateral_usd: Decimal = user_reserves
            .iter()
            .filter(|r| r.collateral_enabled)
            .map(|r| r.supplied_usd)
            .sum();

        let total_debt_usd: Decimal = user_reserves.iter().map(|r| r.debt_usd).sum();

        // TODO: liquidatable_collateral_usd は各リザーブの liquidation_threshold_bps で加重した
        // 正確な清算可能担保を計算すべき。MVP では total_collateral_usd で代替（過大評価になる）
        let liquidatable_collateral_usd = total_collateral_usd;

        let build_elapsed = start.elapsed();
        let captured_at = Utc::now();

        tracing::info!(
            user = %user,
            health_factor = %health_factor,
            total_collateral_usd = %total_collateral_usd,
            total_debt_usd = %total_debt_usd,
            reserves_count = user_reserves.len(),
            build_elapsed_ms = build_elapsed.as_millis(),
            "ユーザーポジションスナップショット構築完了"
        );

        Ok(UserPosition {
            id: Uuid::new_v4(),
            user: user.clone(),
            reserves: user_reserves,
            health_factor,
            total_collateral_usd,
            total_debt_usd,
            liquidatable_collateral_usd,
            captured_at,
            build_elapsed_secs: build_elapsed.as_secs(),
        })
    }

    /// リザーブスナップショットを構築
    pub async fn build_reserve_snapshot(
        &self,
        asset: &AssetType,
    ) -> Result<ReserveSnapshot> {
        let config = self.aave_view.get_reserve_config(asset).await?;
        let price_data = self.oracle.get_price(asset).await?;
        let reserve_data = self.aave_view.get_reserve_data(asset).await?;

        let unit = Decimal::from(10u64.pow(config.decimals as u32));
        // total_debt_amount: raw 借入残高をアセット単位（10^decimals 除算）に変換
        let total_debt_amount = Decimal::from(
            reserve_data.total_stable_debt + reserve_data.total_variable_debt,
        ) / unit;

        Ok(ReserveSnapshot {
            id: Uuid::new_v4(),
            asset_type: asset.clone(),
            symbol: asset.split("::").last().unwrap_or(asset).to_string(),
            total_debt_amount,
            liquidation_bonus_bps: config.liquidation_bonus_bps,
            liquidation_threshold_bps: config.liquidation_threshold_bps,
            ltv_bps: config.ltv_bps,
            price_usd: price_data.price_usd,
            decimals: config.decimals,
            is_active: config.active && !config.paused && !config.frozen,
            borrowing_enabled: config.borrowing_enabled,
            collateral_enabled: config.ltv_bps > 0,
            captured_at: Utc::now(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapters::aave_view::{
        AaveAccountData, MockAaveViewAdapter, ReserveConfig,
    };
    use crate::adapters::oracle::MockOracleAdapter;
    use rust_decimal_macros::dec;

    fn make_test_adapter() -> (Arc<MockAaveViewAdapter>, Arc<MockOracleAdapter>) {
        let account_data = AaveAccountData {
            total_collateral_base: 1_000_000_000, // 10 USD @ 8 decimals
            total_debt_base: 500_000_000,         // 5 USD
            available_borrow_base: 0,
            current_liquidation_threshold: 8000,
            ltv: 7500,
            health_factor_ray: (RAY as u128) * 95 / 100, // HF = 0.95
        };

        let reserve_config = ReserveConfig {
            asset_type: "0x1::aptos_coin::AptosCoin".to_string(),
            ltv_bps: 7500,
            liquidation_threshold_bps: 8000,
            liquidation_bonus_bps: 10500,
            decimals: 8,
            active: true,
            frozen: false,
            paused: false,
            borrowing_enabled: true,
            stable_rate_borrowing_enabled: false,
            asset_type_id: 0,
        };

        let aave_view = Arc::new(
            MockAaveViewAdapter::new()
                .with_account_data("0xtest".to_string(), account_data)
                .with_reserve("0x1::aptos_coin::AptosCoin".to_string(), reserve_config),
        );

        let oracle = Arc::new(
            MockOracleAdapter::new()
                .with_price("0x1::aptos_coin::AptosCoin".to_string(), dec!(10.0)),
        );

        (aave_view, oracle)
    }

    #[tokio::test]
    async fn スナップショット構築が成功する() {
        let (aave_view, oracle) = make_test_adapter();
        let builder = SnapshotBuilder::new(aave_view, oracle);
        let result = builder.build_user_position(&"0xtest".to_string()).await;
        assert!(result.is_ok());
        let pos = result.unwrap();
        assert_eq!(pos.user, "0xtest");
    }
}
