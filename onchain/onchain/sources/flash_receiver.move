/// Flash-loan execution path (Aptos receipt-based, NOT callback-based).
///
/// EVM との違い (重要):
///   EVM では flash loan receiver が `executeOperation()` コールバックを実装する別コントラクト。
///   Aptos / Move では線形型システムによるレシートベース:
///     1. `flash_loan_simple(...)` → 借り入れトークンが caller の primary FA store に入金され
///        `SimpleFlashLoansReceipt` (drop 不可の線形型) が返る
///     2. 借り入れ資金で清算・スワップを実行
///     3. `pay_flash_loan_simple(signer, receipt)` → Aave が (principal + premium) を
///        signer の primary FA store から pull し、receipt を消費 (破棄)
///   すべて同一トランザクション内で完結する。コールバック不要。
///
/// SimpleFlashLoansReceipt フィールドへの外部アクセスについて:
///   Move の可視性ルールにより、struct フィールドは定義モジュール外から直接読めない。
///   premium 等の値は aave_pool::flashloan_logic が公開している getter 関数を使って取得する:
///     get_simple_flashloan_total_premium(&receipt)  → premium 量
///     get_simple_flashloan_current_amount(&receipt) → principal 量
module liquidation_executor::flash_receiver {
    use std::signer;

    use aptos_framework::fungible_asset::Metadata;
    use aptos_framework::object;
    use aptos_framework::primary_fungible_store;

    use aave_pool::flashloan_logic;
    use aave_pool::liquidation_logic;

    use liquidation_executor::config;
    use liquidation_executor::dex_adapter_mock;
    use liquidation_executor::errors;
    use liquidation_executor::events;

    // ── u256 / u64 safety constant ────────────────────────────────────────────

    /// u64 の最大値を u256 で表現。narrowing cast の境界チェックに使う。
    const MAX_U64: u256 = 18446744073709551615;

    // ── Flash-loan path entry point ───────────────────────────────────────────

    /// フラッシュローン清算の全フロー (同一トランザクション内):
    ///   flash_loan_simple
    ///     → liquidation_call (collateral_before/after で受け取り量を計測)
    ///       → dex_swap (collateral → flash_loan_asset)
    ///         → pay_flash_loan_simple (principal + premium を返済)
    ///           → min_profit アサート → treasury へ利益送金
    ///
    /// receive_a_token = false を選択する理由:
    ///   underlying collateral を直接受け取ることで、
    ///   aToken → underlying 変換コストを回避し、DEX スワップとの互換性を高める。
    ///
    /// 前提: operator (account signer) の primary FA store に flash_loan_asset / collateral_asset の
    ///       ストアが存在すること。Aave 清算実行前に Aptos framework が自動作成する場合もあるが、
    ///       事前に ensure_primary_store_exists を呼ぶことを推奨する。
    public fun execute_flash_path(
        account: &signer,
        target_user: address,
        debt_asset: address,
        collateral_asset: address,
        debt_to_cover: u256,
        flash_loan_asset: address,
        flash_loan_amount: u256,
        dex_id: u8,
        min_out: u256,
        min_profit: u256,
        swap_params: vector<u8>,
    ) {
        assert!(flash_loan_amount > 0, errors::zero_flash_loan_amount());

        let operator_addr = signer::address_of(account);

        // ── ① flash_loan_asset の開始残高を記録 ──────────────────────────────
        // 全操作前の基準残高。最終的な net profit = 終了残高 - 開始残高。
        let balance_start = fa_balance(operator_addr, flash_loan_asset);

        // ── ② Aave フラッシュローン借り入れ ──────────────────────────────────
        // flash_loan_simple が flash_loan_amount を operator_addr の FA store に入金し、
        // SimpleFlashLoansReceipt (drop 不可線形型) を返す。
        // referral_code = 0 (リファーラル不使用)
        let receipt = flashloan_logic::flash_loan_simple(
            account,
            operator_addr,   // receiver_address: 借り入れトークンの送り先
            flash_loan_asset,
            flash_loan_amount,
            0u16,
        );

        // ── ③ collateral の清算前残高を記録 ────────────────────────────────
        let collateral_before = fa_balance(operator_addr, collateral_asset);

        // ── ④ Aave 清算呼び出し ────────────────────────────────────────────
        // account から debt_to_cover の debt_asset を Aave に支払い、
        // account の collateral_asset FA store が増加する。
        // receive_a_token = false: underlying collateral を受け取る (aToken ではなく)
        liquidation_logic::liquidation_call(
            account,
            collateral_asset,
            debt_asset,
            target_user,
            debt_to_cover,
            false, // receive underlying, not aToken
        );

        // ── ⑤ 受け取ったコラテラル量を残高差分で計算 ──────────────────────
        // liquidation_call は戻り値を返さない (public entry fun)。
        // FA primary store の balance diff でコラテラル受け取り量を確定する。
        let collateral_after  = fa_balance(operator_addr, collateral_asset);
        assert!(collateral_after >= collateral_before, errors::liquidation_failed());
        let collateral_received = collateral_after - collateral_before;

        // ── ⑥ コラテラル → flash_loan_asset にスワップ ────────────────────
        // スワップ出力が flash_loan_asset の返済原資になる。
        // min_out = off-chain bot が設定するスリッページ下限。
        let swap_out = dex_adapter_mock::swap(
            account,
            collateral_asset,
            flash_loan_asset,
            collateral_received,
            min_out,
            dex_id,
            swap_params,
        );
        // dex_adapter_mock 内で assert!(out >= min_out) 済みだが、
        // 安全のため executor 側でも二重チェックする。
        assert!(swap_out >= min_out, errors::swap_insufficient_output());

        // ── ⑦ 返済必要額を receipt getter で取得 ─────────────────────────
        // SimpleFlashLoansReceipt のフィールドは外部モジュールから直接アクセス不可。
        // flashloan_logic が公開している getter 関数を使って取得する。
        let repay_principal = flashloan_logic::get_simple_flashloan_current_amount(&receipt);
        let repay_premium   = flashloan_logic::get_simple_flashloan_total_premium(&receipt);
        let total_repayment = repay_principal + repay_premium;

        // ── ⑧ 返済前残高チェック ────────────────────────────────────────────
        // pay_flash_loan_simple は内部で不足時に abort するが、
        // 事前チェックにより明示的な abort code を返す。
        let balance_before_repay = fa_balance(operator_addr, flash_loan_asset);
        assert!(balance_before_repay >= total_repayment, errors::cannot_repay_flash_loan());

        // ── ⑨ フラッシュローン返済 ───────────────────────────────────────
        // pay_flash_loan_simple が (principal + premium) を operator の FA store から pull し、
        // receipt を消費する (Move の線形型ルールにより receipt はここで必ず消費される)。
        flashloan_logic::pay_flash_loan_simple(account, receipt);

        // ── ⑩ 利益計算と min_profit チェック ────────────────────────────
        let balance_end = fa_balance(operator_addr, flash_loan_asset);
        // 返済後残高 >= 開始残高 であれば利益。
        assert!(balance_end >= balance_start, errors::insufficient_profit());
        let profit = balance_end - balance_start;
        assert!(profit >= min_profit, errors::insufficient_profit());

        // ── ⑪ 利益をトレジャリーへ送金 ─────────────────────────────────
        let treasury = config::get_treasury();
        fa_transfer_u256(account, flash_loan_asset, treasury, profit);

        events::emit_profit_transferred(treasury, flash_loan_asset, profit);
        events::emit_liquidation_succeeded(
            operator_addr,
            target_user,
            debt_asset,
            collateral_asset,
            debt_to_cover,
            true,
        );
    }

    // ── FA helpers (module-private) ───────────────────────────────────────────

    /// FA primary store の残高を u256 で返す。
    /// Aptos FA は u64 ベースだが、Aave の内部計算は u256 を使うため変換する。
    fun fa_balance(owner: address, asset_addr: address): u256 {
        let metadata = object::address_to_object<Metadata>(asset_addr);
        (primary_fungible_store::balance(owner, metadata) as u256)
    }

    /// u256 の amount を u64 に安全にキャストして FA transfer を実行する。
    /// Aptos FA は u64 ベースのため、DeFi 実用範囲内の amount であれば u64 に収まる。
    fun fa_transfer_u256(
        sender: &signer,
        asset_addr: address,
        recipient: address,
        amount: u256,
    ) {
        // u256 → u64 narrowing: amount が u64 範囲外であれば abort
        assert!(amount <= MAX_U64, errors::invalid_argument());
        let metadata = object::address_to_object<Metadata>(asset_addr);
        primary_fungible_store::transfer(sender, metadata, recipient, (amount as u64));
    }
}
