/// スワッププランナー
/// 清算後に実行するDEXスワップの実行情報を構築する
///
/// 責務:
///   - スワップに使用するDEX / ルートメタデータの選択
///   - オンチェーンモジュールに渡す swap_params（不透明バイト列）の生成
///   - スリッページ保護のための min_out 計算
///   - 実行期限 deadline (u64 秒) の設定
///
/// 設計:
///   DexAdapter トレイトを介して異なるDEXアダプターを差し替え可能にする。
///   現在は DefaultDexAdapter（プレースホルダー実装）のみ提供。
///
/// オンチェーン ABI との対応:
///   SwapPlan.dex_id      → dex_id: u8
///   SwapPlan.swap_params → swap_params: vector<u8>  (不透明バイト列)
///   SwapPlan.min_out     → min_out: u256
///   SwapPlan.deadline    → deadline: u64

use anyhow::Result;
use chrono::Utc;
use rust_decimal::Decimal;
use serde_json::json;

use crate::domain::{AssetType, RiskConfig};

/// スワッププランの出力（オンチェーン ABI フィールドに直接対応）
#[derive(Debug, Clone)]
pub struct SwapPlan {
    /// DEX 識別子 (on-chain: dex_id: u8)
    pub dex_id: u8,
    /// DEX スワップパラメータ、不透明バイト列 (on-chain: swap_params: vector<u8>)
    /// 内容の解釈はオンチェーン DEX アダプターが行う
    pub swap_params: Vec<u8>,
    /// 最小受取量 raw 単位 (on-chain: min_out: u256)
    pub min_out: u128,
    /// 実行期限 Unix タイムスタンプ 秒 (on-chain: deadline: u64)
    pub deadline: u64,
}

/// DEX アダプタートレイト
/// 将来的に LiquidSwap / PancakeSwap / Echelon 等の具体的なDEXアダプターに差し替える
pub trait DexAdapter: Send + Sync {
    /// DEX 識別子 (u8、オンチェーン dex_id に対応)
    fn dex_id(&self) -> u8;

    /// ログ・デバッグ用の名前（オンチェーンには渡さない）
    fn adapter_name(&self) -> &str;

    /// スワップパラメータを不透明バイト列として構築する
    /// (on-chain: swap_params: vector<u8>)
    ///
    /// 内容はオンチェーンの対応 DEX アダプターが解釈する。
    /// オフチェーンでは内容を解釈せず、そのままペイロードに乗せる。
    ///
    /// TODO: 実際の DEX アダプターでは、BCS エンコードまたは DEX 固有の
    ///       バイトフォーマットで encode すること
    fn build_swap_params(
        &self,
        sell_asset: &AssetType,
        buy_asset: &AssetType,
        sell_amount_raw: u128,
    ) -> Result<Vec<u8>>;

    /// スワップ後の期待受取量（raw）を推定する
    /// 現価格比率に基づく近似計算（実DEX実装ではクォートAPIを使用）
    fn estimate_out(
        &self,
        sell_asset: &AssetType,
        buy_asset: &AssetType,
        sell_amount_raw: u128,
        sell_price_usd: Decimal,
        buy_price_usd: Decimal,
    ) -> Result<u128>;
}

/// デフォルト DEX アダプター（プレースホルダー実装）
///
/// TODO: 実際のDEXアダプターに置き換える
///   - LiquidSwapAdapter: LiquidSwap DEX（Aptos ネイティブ）、dex_id = 1
///   - PancakeSwapAdapter: PancakeSwap on Aptos、dex_id = 2
///   - EchelonAdapter: Echelon Market、dex_id = 3
/// TODO: build_swap_params は実際の BCS/DEX バイトフォーマットで encode すること
/// TODO: estimate_out は実際のDEXクォートAPIを使用して正確な受取量を計算すること
pub struct DefaultDexAdapter {
    /// オンチェーン dex_id (u8)
    dex_id: u8,
    /// ログ用の名前
    name: &'static str,
}

impl DefaultDexAdapter {
    pub fn new(dex_id: u8) -> Self {
        Self {
            dex_id,
            name: "default_dex",
        }
    }

    pub fn with_name(dex_id: u8, name: &'static str) -> Self {
        Self { dex_id, name }
    }
}

impl DexAdapter for DefaultDexAdapter {
    fn dex_id(&self) -> u8 {
        self.dex_id
    }

    fn adapter_name(&self) -> &str {
        self.name
    }

    fn build_swap_params(
        &self,
        sell_asset: &AssetType,
        buy_asset: &AssetType,
        sell_amount_raw: u128,
    ) -> Result<Vec<u8>> {
        // TODO: 実際のDEXルーティングAPIを呼び出し、BCS または DEX 固有のバイト列を生成する
        // プレースホルダー: JSON をバイト列にエンコードする
        // オンチェーン DEX アダプターはこのバイト列を直接解釈するため、
        // 実装時は DEX の期待するフォーマットに合わせること
        let payload = json!({
            "sell_asset": sell_asset,
            "buy_asset": buy_asset,
            "sell_amount": sell_amount_raw.to_string(),
            "route": "direct",
        });
        Ok(payload.to_string().into_bytes())
    }

    fn estimate_out(
        &self,
        _sell_asset: &AssetType,
        _buy_asset: &AssetType,
        sell_amount_raw: u128,
        sell_price_usd: Decimal,
        buy_price_usd: Decimal,
    ) -> Result<u128> {
        // TODO: 実際のDEXクォートAPIで正確なアウトプットを計算する
        // 現在は価格比率に基づく近似計算（DEX手数料は profit_estimator 側で別途考慮）
        if buy_price_usd == Decimal::ZERO {
            anyhow::bail!("買いアセット（デット）の価格がゼロ");
        }
        let sell_usd = Decimal::from(sell_amount_raw) * sell_price_usd;
        let out_raw = (sell_usd / buy_price_usd)
            .floor()
            .to_string()
            .parse::<u128>()
            .unwrap_or(0);
        Ok(out_raw)
    }
}

/// スワッププランナー
pub struct SwapPlanner {
    adapter: Box<dyn DexAdapter>,
    risk_config: RiskConfig,
    /// 実行期限（秒）: プラン生成時刻からの有効時間
    deadline_secs: u64,
}

impl SwapPlanner {
    pub fn new(
        adapter: Box<dyn DexAdapter>,
        risk_config: RiskConfig,
        deadline_secs: u64,
    ) -> Self {
        Self {
            adapter,
            risk_config,
            deadline_secs,
        }
    }

    /// スワッププランを構築する
    ///
    /// # パラメータ
    /// - sell_asset: 売却アセット（担保アセット、清算で受け取ったもの）
    /// - buy_asset: 購入アセット（デットアセット、フラッシュローン返済用）
    /// - sell_amount_raw: 売却量（raw 単位）
    /// - sell_price_usd: 売却アセット現在価格 USD
    /// - buy_price_usd: 購入アセット現在価格 USD
    pub fn plan(
        &self,
        sell_asset: &AssetType,
        buy_asset: &AssetType,
        sell_amount_raw: u128,
        sell_price_usd: Decimal,
        buy_price_usd: Decimal,
    ) -> Result<SwapPlan> {
        // swap_params 構築（不透明バイト列）
        let swap_params =
            self.adapter
                .build_swap_params(sell_asset, buy_asset, sell_amount_raw)?;

        // 期待受取量（raw）の推定
        let expected_out = self.adapter.estimate_out(
            sell_asset,
            buy_asset,
            sell_amount_raw,
            sell_price_usd,
            buy_price_usd,
        )?;

        // スリッページを考慮した最小受取量
        // min_out = expected_out * (1 - slippage_bps / 10000)
        let slippage_factor = Decimal::ONE
            - Decimal::from(self.risk_config.slippage_buffer_bps) / Decimal::from(10000u32);
        let min_out = (Decimal::from(expected_out) * slippage_factor)
            .floor()
            .to_string()
            .parse::<u128>()
            .unwrap_or(0);

        // 実行期限 (u64 秒、on-chain deadline と同一セマンティクス)
        let now_secs = Utc::now().timestamp() as u64;
        let deadline = now_secs.saturating_add(self.deadline_secs);

        tracing::info!(
            dex_id = self.adapter.dex_id(),
            adapter_name = self.adapter.adapter_name(),
            sell_asset = %sell_asset,
            buy_asset = %buy_asset,
            sell_amount_raw = sell_amount_raw,
            expected_out = expected_out,
            min_out = min_out,
            slippage_bps = self.risk_config.slippage_buffer_bps,
            swap_params_len = swap_params.len(),
            deadline = deadline,
            "スワッププラン構築完了"
        );

        Ok(SwapPlan {
            dex_id: self.adapter.dex_id(),
            swap_params,
            min_out,
            deadline,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_decimal_macros::dec;

    fn make_planner(dex_id: u8) -> SwapPlanner {
        SwapPlanner::new(
            Box::new(DefaultDexAdapter::new(dex_id)),
            RiskConfig::default(),
            60,
        )
    }

    #[test]
    fn スワッププランが正しいmin_outを計算する() {
        let planner = make_planner(1);

        // APT → USDC: APT @ $10、USDC @ $1
        // sell_amount_raw = 100_000_000 (= 1.0 APT with 8 decimals)
        // expected_out = 100_000_000 * 10 / 1 = 1_000_000_000
        // min_out = 1_000_000_000 * (1 - 50/10000) = 995_000_000
        let result = planner.plan(
            &"APT".to_string(),
            &"USDC".to_string(),
            100_000_000u128,
            dec!(10.0),
            dec!(1.0),
        );

        assert!(result.is_ok());
        let plan = result.unwrap();
        assert_eq!(plan.dex_id, 1u8);
        assert!(plan.min_out < 1_000_000_000, "min_out はスリッページ控除後なので expected_out より小さい");
        assert!(plan.min_out > 0, "min_out が正の値");
        let now_secs = Utc::now().timestamp() as u64;
        assert!(plan.deadline > now_secs, "期限が未来");
    }

    #[test]
    fn swap_paramsが不透明バイト列として出力される() {
        let planner = make_planner(2);

        let result = planner.plan(
            &"0xAPT::aptos_coin::AptosCoin".to_string(),
            &"0xUSDC::coin::USDC".to_string(),
            50_000_000u128,
            dec!(8.0),
            dec!(1.0),
        );

        assert!(result.is_ok());
        let plan = result.unwrap();
        // swap_params は Vec<u8>（不透明バイト列）
        assert!(!plan.swap_params.is_empty(), "swap_params が空でない");
        // プレースホルダー実装は JSON バイト列を返す
        let parsed: serde_json::Value =
            serde_json::from_slice(&plan.swap_params).expect("プレースホルダーは JSON バイト");
        assert_eq!(parsed["route"], "direct");
    }

    #[test]
    fn dex_idがu8として伝搬される() {
        let planner = make_planner(42u8);
        let result = planner.plan(
            &"APT".to_string(),
            &"USDC".to_string(),
            100_000_000u128,
            dec!(10.0),
            dec!(1.0),
        );
        let plan = result.unwrap();
        assert_eq!(plan.dex_id, 42u8);
    }

    #[test]
    fn deadlineが秒単位のu64である() {
        let planner = make_planner(0);
        let result = planner.plan(
            &"APT".to_string(),
            &"USDC".to_string(),
            100_000_000u128,
            dec!(10.0),
            dec!(1.0),
        );
        let plan = result.unwrap();
        let now = Utc::now().timestamp() as u64;
        // deadline は現在時刻 + 60 秒付近
        assert!(plan.deadline >= now, "deadline は現在時刻以降");
        assert!(plan.deadline <= now + 120, "deadline は合理的な範囲内（最大2分後）");
    }

    #[test]
    fn 買いアセット価格がゼロの場合エラーを返す() {
        let planner = make_planner(0);
        let result = planner.plan(
            &"APT".to_string(),
            &"USDC".to_string(),
            100_000_000u128,
            dec!(10.0),
            dec!(0.0), // ゼロ価格
        );
        assert!(result.is_err());
    }
}
