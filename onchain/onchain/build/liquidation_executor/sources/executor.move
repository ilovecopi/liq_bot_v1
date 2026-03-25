/// Main entry-point module for the liquidation executor.
///
/// off-chain bot との役割分担:
///   off-chain bot (決定エンジン):
///     - candidate monitoring, HF screening, revalidation / preflight
///     - debt/collateral selection, repay sizing, flash-loan decision
///     - profit estimation, execution plan building, tx sending
///
///   このモジュール (実行エンジン):
///     - 最小限の前提条件チェック (operator / pause / deadline / allowlist)
///     - フラッシュローンの実行 (flash_receiver に委譲)
///     - Aave 清算の呼び出し (prefunded path)
///     - コラテラル → デット資産のスワップ
///     - 利益の min_profit チェックとトレジャリーへの送金
///     - イベントの発行
///
/// Off-chain execution plan — off-chain bot が本モジュールに渡すパラメーター:
///   target_user       : 清算対象ユーザーアドレス
///   debt_asset        : 返済するデット資産 (FA metadata address)
///   collateral_asset  : 受け取るコラテラル資産 (FA metadata address)
///   debt_to_cover     : 返済するデット量 (u256, Aave internal scaling)
///   use_flash_loan    : フラッシュローンを使うか否か
///   flash_loan_asset  : フラッシュローンで借りる資産 (通常 = debt_asset)
///   flash_loan_amount : フラッシュローン借り入れ量 (u256)
///   dex_id            : 使用する DEX の ID (u8, off-chain bot と合わせる)
///   swap_params       : DEX ルート等の opaque パラメーター (vector<u8>)
///   min_out           : スワップ最小出力 (slippage protection, u256)
///   min_profit        : 最小利益 (bot が事前に計算して設定, u256)
///   deadline          : Unix タイムスタンプ秒, これを過ぎたら abort
module liquidation_executor::executor {
    use std::signer;
    use aptos_framework::fungible_asset::Metadata;
    use aptos_framework::object;
    use aptos_framework::primary_fungible_store;
    use aptos_framework::timestamp;

    use aave_pool::liquidation_logic;

    use liquidation_executor::config;
    use liquidation_executor::dex_adapter_mock;
    use liquidation_executor::errors;
    use liquidation_executor::events;
    use liquidation_executor::flash_receiver;

    // ── u256 / u64 safety ────────────────────────────────────────────────────

    const MAX_U64: u256 = 18446744073709551615;

    // ── Public entry: flash-loan or prefunded liquidation ─────────────────────

    /// 清算を実行する。use_flash_loan = true の場合はフラッシュローン経由。
    ///
    /// 呼び出し元は registered operator でなければならない (config.move 参照)。
    /// 全安全チェック (pause / deadline / allowlist / min_out / min_profit) を実施。
    public entry fun execute_liquidation(
        account: &signer,
        target_user: address,
        debt_asset: address,
        collateral_asset: address,
        debt_to_cover: u256,
        use_flash_loan: bool,
        flash_loan_asset: address,
        flash_loan_amount: u256,
        dex_id: u8,
        min_out: u256,
        min_profit: u256,
        deadline: u64,
        swap_params: vector<u8>,
    ) {
        let caller = signer::address_of(account);
        assert_preconditions(caller, debt_asset, collateral_asset, dex_id, deadline);

        events::emit_liquidation_started(
            caller, target_user, debt_asset, collateral_asset, debt_to_cover, use_flash_loan,
        );

        if (use_flash_loan) {
            flash_receiver::execute_flash_path(
                account,
                target_user,
                debt_asset,
                collateral_asset,
                debt_to_cover,
                flash_loan_asset,
                flash_loan_amount,
                dex_id,
                min_out,
                min_profit,
                swap_params,
            );
        } else {
            execute_prefunded_path(
                account,
                target_user,
                debt_asset,
                collateral_asset,
                debt_to_cover,
                dex_id,
                min_out,
                min_profit,
                swap_params,
            );
        };
    }

    /// Prefunded (非フラッシュ) 清算エントリーポイント。
    ///
    /// operator が debt_asset を事前に保有している場合に使用。
    /// フラッシュローンプレミアムが不要な小規模ポジション、
    /// またはフラッシュローン容量が不足している場合の fallback として有用。
    public entry fun execute_liquidation_prefunded(
        account: &signer,
        target_user: address,
        debt_asset: address,
        collateral_asset: address,
        debt_to_cover: u256,
        dex_id: u8,
        min_out: u256,
        min_profit: u256,
        deadline: u64,
        swap_params: vector<u8>,
    ) {
        let caller = signer::address_of(account);
        assert_preconditions(caller, debt_asset, collateral_asset, dex_id, deadline);

        events::emit_liquidation_started(
            caller, target_user, debt_asset, collateral_asset, debt_to_cover, false,
        );

        execute_prefunded_path(
            account,
            target_user,
            debt_asset,
            collateral_asset,
            debt_to_cover,
            dex_id,
            min_out,
            min_profit,
            swap_params,
        );
    }

    // ── Internal: prefunded path ─────────────────────────────────────────────

    /// Prefunded 清算の内部フロー:
    ///   1. Aave liquidation_call (debt_asset を使って collateral_asset を取得)
    ///   2. FA balance diff でコラテラル受け取り量を確定
    ///   3. collateral_asset → debt_asset にスワップ (異なる資産の場合)
    ///   4. min_profit チェック
    ///   5. トレジャリーへの利益送金
    ///
    /// receive_a_token = false を選択する理由:
    ///   underlying collateral を直接受け取ることで aToken 変換コストを回避。
    ///   DEX スワップとの互換性が高い。
    fun execute_prefunded_path(
        account: &signer,
        target_user: address,
        debt_asset: address,
        collateral_asset: address,
        debt_to_cover: u256,
        dex_id: u8,
        min_out: u256,
        min_profit: u256,
        swap_params: vector<u8>,
    ) {
        let operator_addr = signer::address_of(account);

        // ── ① 清算前の collateral 残高を記録 ────────────────────────────────
        let collateral_before = fa_balance(operator_addr, collateral_asset);

        // ── ② Aave 清算呼び出し ──────────────────────────────────────────────
        // operator は debt_to_cover の debt_asset を保有していなければならない。
        // collateral_asset が operator の FA store に入金される。
        //
        // 引数順序 (Aave Aptos の公式シグネチャに従う):
        //   liquidation_call(account, collateral_asset, debt_asset, user, debt_to_cover, receive_a_token)
        //
        // receive_a_token = false: underlying collateral を受け取る (aToken ではなく)
        liquidation_logic::liquidation_call(
            account,
            collateral_asset,
            debt_asset,
            target_user,
            debt_to_cover,
            false,
        );

        // ── ③ 受け取ったコラテラル量を残高差分で確定 ────────────────────────
        // liquidation_call は public entry fun のため戻り値なし。
        // FA balance の before/after diff でコラテラル受け取り量を計算する。
        let collateral_after = fa_balance(operator_addr, collateral_asset);
        assert!(collateral_after >= collateral_before, errors::liquidation_failed());
        let collateral_received = collateral_after - collateral_before;

        // ── ④ コラテラル → debt_asset にスワップ (資産が異なる場合) ─────────
        let profit: u256;
        if (collateral_asset == debt_asset) {
            // 同一資産: 清算で受け取ったコラテラル自体が利益の一部
            // profit = collateral_received - debt_to_cover (清算に費やした原資)
            // ただし collateral_received > debt_to_cover が清算ボーナスで保証される。
            assert!(collateral_received >= debt_to_cover, errors::insufficient_profit());
            profit = collateral_received - debt_to_cover;
        } else {
            // 異なる資産: スワップで debt_asset に変換して利益を確定
            let swap_out = dex_adapter_mock::swap(
                account,
                collateral_asset,
                debt_asset,
                collateral_received,
                min_out,
                dex_id,
                swap_params,
            );
            assert!(swap_out >= min_out, errors::swap_insufficient_output());
            // profit = スワップで得た debt_asset - 清算に費やした debt_asset
            assert!(swap_out >= debt_to_cover, errors::insufficient_profit());
            profit = swap_out - debt_to_cover;
        };

        assert!(profit >= min_profit, errors::insufficient_profit());

        // ── ⑤ 利益をトレジャリーへ送金 ──────────────────────────────────────
        let treasury = config::get_treasury();
        fa_transfer_u256(account, debt_asset, treasury, profit);

        events::emit_profit_transferred(treasury, debt_asset, profit);
        events::emit_liquidation_succeeded(
            operator_addr, target_user, debt_asset, collateral_asset, debt_to_cover, false,
        );
    }

    // ── Internal: shared precondition checks ─────────────────────────────────

    fun assert_preconditions(
        caller: address,
        debt_asset: address,
        collateral_asset: address,
        dex_id: u8,
        deadline: u64,
    ) {
        config::assert_operator(caller);
        config::assert_not_paused();
        // deadline は秒単位。off-chain bot も秒 (Unix timestamp) で統一すること。
        assert!(timestamp::now_seconds() <= deadline, errors::deadline_expired());
        config::assert_supported_asset(debt_asset);
        config::assert_supported_asset(collateral_asset);
        config::assert_supported_dex(dex_id);
    }

    // ── FA helpers (module-private) ───────────────────────────────────────────

    fun fa_balance(owner: address, asset_addr: address): u256 {
        let metadata = object::address_to_object<Metadata>(asset_addr);
        (primary_fungible_store::balance(owner, metadata) as u256)
    }

    fun fa_transfer_u256(
        sender: &signer,
        asset_addr: address,
        recipient: address,
        amount: u256,
    ) {
        assert!(amount <= MAX_U64, errors::invalid_argument());
        let metadata = object::address_to_object<Metadata>(asset_addr);
        primary_fungible_store::transfer(sender, metadata, recipient, (amount as u64));
    }
}
