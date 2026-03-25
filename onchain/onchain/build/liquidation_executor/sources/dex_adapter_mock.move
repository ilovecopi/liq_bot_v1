/// Mock DEX adapter for testing and MVP fallback.
///
/// This module defines the minimal swap interface boundary.
/// Real DEX integration requires replacing `swap_internal` with a concrete
/// call to an on-chain DEX module.
///
/// アーキテクチャ上の注意:
///   off-chain bot は dex_id と swap_params (opaque bytes) を渡す。
///   このアダプターは dex_id をディスパッチキーとして使い、対応するDEXモジュールを呼ぶ予定。
///   現時点では Mock のみ実装。
///
/// TODO(要確認・要実装): 本番DEXアダプターの追加手順
///   1. Aptos 上の対象DEX (例: Liquidswap, PancakeSwap Aptos, Econia) の公式モジュールアドレスを確認
///   2. swap 関数シグネチャを確認
///   3. dex_id ごとに分岐する dispatcher を実装
///   4. swap_params の encoding scheme を off-chain bot と合わせる
module liquidation_executor::dex_adapter_mock {
    use liquidation_executor::errors;

    // DEX ID constants (off-chain bot と合わせること)
    const DEX_ID_MOCK: u8 = 0;
    // TODO(要追加): const DEX_ID_LIQUIDSWAP: u8 = 1;
    // TODO(要追加): const DEX_ID_PANCAKE: u8 = 2;

    /// Swap `amount_in` of `asset_in` for `asset_out`, enforcing `min_out`.
    /// Returns the amount of `asset_out` received.
    ///
    /// Parameters:
    ///   account    - signer whose token balances are debited/credited
    ///   asset_in   - FA metadata address of input token
    ///   asset_out  - FA metadata address of output token
    ///   amount_in  - amount of asset_in to spend (u256, Aave convention)
    ///   min_out    - minimum acceptable output; abort if below this
    ///   dex_id     - which DEX to route through
    ///   swap_params - opaque route / pool-path bytes from the off-chain bot
    ///
    /// TODO(要確認): Aptos FA の amount は u64 だが Aave は u256 を使う。
    ///               実装時に型変換 (u256 → u64 with overflow check) が必要か確認する。
    public fun swap(
        account: &signer,
        asset_in: address,
        asset_out: address,
        amount_in: u256,
        min_out: u256,
        dex_id: u8,
        _swap_params: vector<u8>,
    ): u256 {
        if (dex_id == DEX_ID_MOCK) {
            swap_mock(account, asset_in, asset_out, amount_in, min_out)
        } else {
            // TODO(要実装): 実際のDEX呼び出しをここに追加する
            abort errors::unsupported_dex()
        }
    }

    // ── Mock implementation (test / local-sim only) ───────────────────────────

    /// Mock swap: simply returns `amount_in` as output (1:1 ratio).
    /// This is intentionally optimistic; real DEX adapters will return less.
    /// min_out check is still enforced so safety tests remain meaningful.
    fun swap_mock(
        _account: &signer,
        _asset_in: address,
        _asset_out: address,
        amount_in: u256,
        min_out: u256,
    ): u256 {
        // Mock: assume 1:1 swap rate with no fees
        let out = amount_in;
        assert!(out >= min_out, errors::swap_insufficient_output());
        // NOTE: In a real adapter, actual FA transfers happen here.
        //       The mock skips them for unit-test isolation.
        out
    }
}
