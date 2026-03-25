/// フラッシュローン判断ストラテジー

use rust_decimal::Decimal;

use crate::domain::FlashLoanDecision;

/// フラッシュローン判断パラメータ
#[derive(Debug, Clone)]
pub struct FlashLoanParams {
    /// 返済必要 USD
    pub repay_amount_usd: Decimal,
    /// 利用可能な自己資金 USD
    pub available_own_funds_usd: Decimal,
    /// フラッシュローン手数料 bps
    pub flash_loan_fee_bps: u32,
    /// フラッシュローンが利用可能か
    pub flash_loan_available: bool,
    /// フラッシュローンプロバイダー名
    pub provider: String,
}

/// フラッシュローン判断サービス
pub struct FlashLoanDecider {
    flash_loan_fee_bps: u32,
}

impl FlashLoanDecider {
    pub fn new(flash_loan_fee_bps: u32) -> Self {
        Self { flash_loan_fee_bps }
    }

    /// フラッシュローン使用を判断
    pub fn decide(&self, params: &FlashLoanParams) -> FlashLoanDecision {
        // 自己資金で足りる場合はフラッシュローン不使用
        if params.available_own_funds_usd >= params.repay_amount_usd {
            tracing::debug!(
                repay_usd = %params.repay_amount_usd,
                own_funds_usd = %params.available_own_funds_usd,
                "自己資金で実行可能"
            );
            return FlashLoanDecision::OwnFunds;
        }

        // フラッシュローンが利用可能か
        if params.flash_loan_available {
            tracing::debug!(
                repay_usd = %params.repay_amount_usd,
                own_funds_usd = %params.available_own_funds_usd,
                fee_bps = params.flash_loan_fee_bps,
                "フラッシュローンを使用"
            );
            return FlashLoanDecision::Use {
                provider: params.provider.clone(),
                fee_bps: params.flash_loan_fee_bps,
            };
        }

        // どちらも不可
        tracing::warn!(
            repay_usd = %params.repay_amount_usd,
            own_funds_usd = %params.available_own_funds_usd,
            "資金不足かつフラッシュローン不可"
        );
        FlashLoanDecision::Infeasible {
            reason: format!(
                "自己資金不足（{}USD）かつフラッシュローン不可",
                params.available_own_funds_usd
            ),
        }
    }

    /// フラッシュローン手数料を計算（USD）
    pub fn compute_fee_usd(&self, repay_amount_usd: Decimal) -> Decimal {
        repay_amount_usd * Decimal::from(self.flash_loan_fee_bps) / Decimal::from(10000u32)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_decimal_macros::dec;

    #[test]
    fn 自己資金で足りる場合はownfunds() {
        let decider = FlashLoanDecider::new(9);
        let params = FlashLoanParams {
            repay_amount_usd: dec!(100),
            available_own_funds_usd: dec!(200),
            flash_loan_fee_bps: 9,
            flash_loan_available: true,
            provider: "Aave".to_string(),
        };
        assert_eq!(decider.decide(&params), FlashLoanDecision::OwnFunds);
    }

    #[test]
    fn 資金不足でフラッシュローン使用() {
        let decider = FlashLoanDecider::new(9);
        let params = FlashLoanParams {
            repay_amount_usd: dec!(1000),
            available_own_funds_usd: dec!(0),
            flash_loan_fee_bps: 9,
            flash_loan_available: true,
            provider: "Aave".to_string(),
        };
        assert!(matches!(decider.decide(&params), FlashLoanDecision::Use { .. }));
    }

    #[test]
    fn フラッシュローン手数料計算() {
        let decider = FlashLoanDecider::new(9); // 0.09%
        let fee = decider.compute_fee_usd(dec!(10000));
        assert_eq!(fee, dec!(9));
    }
}
