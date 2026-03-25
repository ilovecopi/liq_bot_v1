/// Single-DEX adapter — concrete placeholder structure.
///
/// このファイルは特定の 1 DEX との統合のための骨格実装。
/// 現時点では対象 DEX の Aptos 上のモジュールアドレスと関数シグネチャが
/// 公式ソースから未確認のため、実際の DEX 呼び出しは TODO マーカーで示す。
///
/// 実装手順:
///   1. 対象 DEX の公式リポジトリ / ドキュメントで以下を確認:
///      - Aptos 上のデプロイアドレス
///      - swap 関数のモジュールパスとシグネチャ
///      - 入力/出力の型 (FA metadata address か Coin type か)
///   2. Move.toml に DEX パッケージを dependency として追加
///   3. 下記の TODO 箇所を実コードに差し替える
///   4. dex_adapter_mock.move の DEX_ID_MOCK を本アダプターの ID に置き換える
///
/// TODO(要確認・要実装): 以下の DEX 候補から 1 つを選んで実装:
///   - Liquidswap (Pontem Network) — github.com/pontem-network/liquidswap
///   - PancakeSwap Aptos
///   - Econia (オーダーブック型)
///   - Thala Labs
///   公式 Aptos Explorer でデプロイアドレスを確認すること。
module liquidation_executor::dex_adapter_single {
    use liquidation_executor::errors;

    // ── Constants ─────────────────────────────────────────────────────────────

    /// このアダプターが対応する DEX ID。
    /// off-chain bot の dex_id フィールドと合わせること。
    const DEX_ID: u8 = 1;

    // TODO(要確認): 対象 DEX の named address を Move.toml に追加してコメントを外す。
    // const DEX_MODULE_ADDR: address = @<target_dex_named_address>;

    // ── Public swap interface ─────────────────────────────────────────────────

    /// `amount_in` の `asset_in` を `asset_out` にスワップし、受け取った量を返す。
    /// `min_out` を下回ったら abort。
    ///
    /// 引数:
    ///   account     - スワップを実行する signer (FA store の持ち主)
    ///   asset_in    - 入力トークンの FA metadata address
    ///   asset_out   - 出力トークンの FA metadata address
    ///   amount_in   - 入力量 (u256, Aave scaling と合わせる)
    ///   min_out     - 最小出力量 (slippage protection)
    ///   dex_id      - このアダプターの DEX_ID と一致することを確認
    ///   _swap_params - DEX 固有のルート/プール指定 (opaque bytes, off-chain bot が生成)
    ///
    /// Returns: 受け取った asset_out の量 (u256)
    public fun swap(
        account: &signer,
        asset_in: address,
        asset_out: address,
        amount_in: u256,
        min_out: u256,
        dex_id: u8,
        _swap_params: vector<u8>,
    ): u256 {
        assert!(dex_id == DEX_ID, errors::unsupported_dex());

        // TODO(要確認・要実装): 対象 DEX のスワップ関数をここで呼ぶ。
        //
        // 例 (Liquidswap の場合, シグネチャ未確認):
        //   use liquidswap::router;
        //   let out_amount = router::swap_exact_in(
        //       account,
        //       <pool_address>,
        //       asset_in,
        //       amount_in_u64,
        //       min_out_u64,
        //   );
        //   let out_u256 = (out_amount as u256);
        //   assert!(out_u256 >= min_out, errors::swap_insufficient_output());
        //   out_u256
        //
        // TODO(要確認): DEX が u64 ベースの場合、amount_in (u256) → u64 の安全な変換が必要。

        // STUB: DEX が統合されるまでの仮実装
        // このスタブは本番で使用しないこと。
        let _ = account;
        let _ = asset_in;
        let _ = asset_out;
        let out = amount_in; // 仮: 1:1 レート
        assert!(out >= min_out, errors::swap_insufficient_output());
        out
    }

    // ── Accessor ──────────────────────────────────────────────────────────────

    public fun dex_id(): u8 { DEX_ID }
}
