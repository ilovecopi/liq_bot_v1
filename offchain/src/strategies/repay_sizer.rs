/// 返済額サイジング
/// 清算可能な最大返済額を計算

use rust_decimal::Decimal;

/// 返済額計算パラメータ
#[derive(Debug, Clone)]
pub struct RepaySizeParams {
    /// ユーザーの総デット USD
    pub total_debt_usd: Decimal,
    /// 選択デット資産の残高 USD
    pub debt_asset_usd: Decimal,
    /// デット資産の単価 USD
    pub debt_price_usd: Decimal,
    /// デット資産のデシマル
    pub debt_decimals: u8,
    /// 清算可能割合（通常 50%）
    pub max_liquidation_ratio: Decimal,
}

/// 返済額サイジングサービス
pub struct RepaySizer {
    max_liquidation_ratio: Decimal,
}

impl RepaySizer {
    pub fn new(max_liquidation_ratio: Decimal) -> Self {
        Self {
            max_liquidation_ratio,
        }
    }

    /// 返済額（アセット単位）を計算
    /// Aave の清算制限: 1回の清算で返済できるのは最大 50% のデット
    pub fn compute_repay_amount(&self, params: &RepaySizeParams) -> Decimal {
        // 最大返済 USD = デット残高 × 清算率
        let max_repay_usd = params.debt_asset_usd * self.max_liquidation_ratio;

        // アセット単位に変換
        if params.debt_price_usd == Decimal::ZERO {
            return Decimal::ZERO;
        }

        let max_repay_asset = max_repay_usd / params.debt_price_usd;

        // 実際の残高を超えないようにクリップ
        max_repay_asset.min(params.debt_asset_usd / params.debt_price_usd)
    }

    /// 返済額をオンチェーンの最小単位（raw）に変換
    pub fn to_raw_amount(&self, amount_asset: Decimal, decimals: u8) -> u128 {
        let multiplier = Decimal::from(10u64.pow(decimals as u32));
        let raw = amount_asset * multiplier;
        // 保守的に切り捨て
        raw.floor().to_string().parse::<u128>().unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_decimal_macros::dec;

    #[test]
    fn 返済額が50パーセント上限を守る() {
        use rust_decimal_macros::dec;
        let sizer = RepaySizer::new(dec!(0.5));
        let params = RepaySizeParams {
            total_debt_usd: dec!(1000),
            debt_asset_usd: dec!(500),
            debt_price_usd: dec!(1.0), // USDC
            debt_decimals: 6,
            max_liquidation_ratio: dec!(0.5),
        };

        let amount = sizer.compute_repay_amount(&params);
        // $500 × 50% = $250 → 250 USDC
        assert_eq!(amount, dec!(250));
    }

    #[test]
    fn raw変換が正しく動作する() {
        use rust_decimal_macros::dec;
        let sizer = RepaySizer::new(dec!(0.5));
        let raw = sizer.to_raw_amount(dec!(100.5), 6);
        assert_eq!(raw, 100_500_000); // 100.5 * 10^6 = 100,500,000
    }
}
