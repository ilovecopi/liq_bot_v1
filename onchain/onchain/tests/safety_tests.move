// Safety / negative-path tests.
//
// プロトコルの "fail-closed" 安全性を検証する。
#[test_only]
module liquidation_executor::safety_tests {
    use std::vector;
    use aptos_framework::account;
    use aptos_framework::timestamp;

    use liquidation_executor::config;
    use liquidation_executor::errors;
    use liquidation_executor::dex_adapter_mock;
    use liquidation_executor::executor;

    // ── Helpers ───────────────────────────────────────────────────────────────

    fun setup_env(aptos_framework: &signer) {
        timestamp::set_time_has_started_for_testing(aptos_framework);
    }

    fun setup_config_with_operator(operator_addr: address) {
        let admin = account::create_account_for_test(@liquidation_executor);
        config::init_config(&admin, @0xBEEF, vector[operator_addr]);
    }

    fun valid_deadline(): u64 {
        timestamp::now_seconds() + 600
    }

    // ── DEX mock: min_out enforcement ─────────────────────────────────────────

    #[test]
    fun test_dex_mock_swap_ok_above_min_out() {
        let dummy = account::create_account_for_test(@0xABCD);
        let out = dex_adapter_mock::swap(
            &dummy,
            @0xAAA, @0xBBB,
            1000u256,
            800u256,
            0u8,
            vector::empty(),
        );
        assert!(out == 1000u256, 0);
    }

    #[test]
    #[expected_failure(abort_code = errors::E_SWAP_INSUFFICIENT_OUTPUT, location = liquidation_executor::dex_adapter_mock)]
    fun test_dex_mock_swap_fails_below_min_out() {
        let dummy = account::create_account_for_test(@0xABCD);
        dex_adapter_mock::swap(
            &dummy,
            @0xAAA, @0xBBB,
            1000u256,
            1001u256,  // min_out > output → fail
            0u8,
            vector::empty(),
        );
    }

    #[test]
    #[expected_failure(abort_code = errors::E_UNSUPPORTED_DEX, location = liquidation_executor::dex_adapter_mock)]
    fun test_dex_mock_unsupported_dex_id_fails() {
        let dummy = account::create_account_for_test(@0xABCD);
        dex_adapter_mock::swap(
            &dummy,
            @0xAAA, @0xBBB,
            1000u256,
            900u256,
            99u8,
            vector::empty(),
        );
    }

    // ── Zero flash loan amount check ──────────────────────────────────────────

    #[test(aptos_framework = @aptos_framework)]
    #[expected_failure(abort_code = errors::E_ZERO_FLASH_LOAN_AMOUNT, location = liquidation_executor::flash_receiver)]
    fun test_flash_loan_zero_amount_fails(aptos_framework: &signer) {
        setup_env(aptos_framework);
        let operator_addr = @0x1111;
        setup_config_with_operator(operator_addr);
        let operator = account::create_account_for_test(operator_addr);
        executor::execute_liquidation(
            &operator,
            @0xDEAD,
            @0xAAA,
            @0xBBB,
            1000u256,
            true,
            @0xAAA,
            0u256,  // zero flash loan amount → fail
            0u8,
            900u256,
            100u256,
            valid_deadline(),
            vector::empty(),
        );
    }

    // ── Removed operator cannot execute ──────────────────────────────────────

    #[test(aptos_framework = @aptos_framework)]
    #[expected_failure(abort_code = errors::E_NOT_OPERATOR, location = liquidation_executor::config)]
    fun test_removed_operator_cannot_execute(aptos_framework: &signer) {
        setup_env(aptos_framework);
        let operator_addr = @0x1111;
        setup_config_with_operator(operator_addr);

        let admin = account::create_account_for_test(@liquidation_executor);
        config::remove_operator(&admin, operator_addr);

        let removed_op = account::create_account_for_test(operator_addr);
        executor::execute_liquidation_prefunded(
            &removed_op,
            @0xDEAD,
            @0xAAA,
            @0xBBB,
            1000u256,
            0u8,
            900u256,
            100u256,
            valid_deadline(),
            vector::empty(),
        );
    }

    // ── Admin isolation ───────────────────────────────────────────────────────

    #[test]
    #[expected_failure(abort_code = errors::E_NOT_ADMIN, location = liquidation_executor::config)]
    fun test_operator_cannot_pause_protocol() {
        let admin = account::create_account_for_test(@liquidation_executor);
        config::init_config(&admin, @0xBEEF, vector[@0x1111]);
        // @0x1111 is an operator, not the admin. Config lives at @liquidation_executor.
        // set_pause looks up Config at @liquidation_executor, then checks cfg.admin == caller.
        // @0x1111 != @liquidation_executor (= @0xCAFE in dev) → abort NOT_ADMIN.
        let operator = account::create_account_for_test(@0x1111);
        config::set_pause(&operator, true);
    }

    #[test]
    #[expected_failure(abort_code = errors::E_NOT_ADMIN, location = liquidation_executor::config)]
    fun test_operator_cannot_add_operator() {
        let admin = account::create_account_for_test(@liquidation_executor);
        config::init_config(&admin, @0xBEEF, vector[@0x1111]);
        let operator = account::create_account_for_test(@0x1111);
        config::add_operator(&operator, @0x2222);
    }

    // ── Pause → execute blocked ───────────────────────────────────────────────

    #[test(aptos_framework = @aptos_framework)]
    #[expected_failure(abort_code = errors::E_PAUSED, location = liquidation_executor::config)]
    fun test_execution_blocked_when_paused(aptos_framework: &signer) {
        setup_env(aptos_framework);
        let operator_addr = @0x1111;
        setup_config_with_operator(operator_addr);
        let admin = account::create_account_for_test(@liquidation_executor);
        config::set_pause(&admin, true);

        let operator = account::create_account_for_test(operator_addr);
        executor::execute_liquidation(
            &operator,
            @0xDEAD,
            @0xAAA,
            @0xBBB,
            1000u256,
            false,
            @0x0,
            0u256,
            0u8,
            900u256,
            100u256,
            valid_deadline(),
            vector::empty(),
        );
    }
}
