// Unit tests for executor.move entry points.
//
// テスト方針:
//   Aave および実際のDEXへの依存は現時点でスタブのため、
//   precondition チェック (operator, pause, deadline, allowlist) を中心にテストする。
#[test_only]
module liquidation_executor::executor_tests {
    use std::vector;
    use aptos_framework::account;
    use aptos_framework::timestamp;

    use liquidation_executor::config;
    use liquidation_executor::executor;
    use liquidation_executor::errors;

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

    // ── Precondition: operator check ─────────────────────────────────────────

    #[test(aptos_framework = @aptos_framework)]
    #[expected_failure(abort_code = errors::E_NOT_OPERATOR, location = liquidation_executor::config)]
    fun test_execute_prefunded_non_operator_fails(aptos_framework: &signer) {
        setup_env(aptos_framework);
        setup_config_with_operator(@0x1111);
        let stranger = account::create_account_for_test(@0x9999);
        executor::execute_liquidation_prefunded(
            &stranger,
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

    // ── Precondition: pause check ─────────────────────────────────────────────

    #[test(aptos_framework = @aptos_framework)]
    #[expected_failure(abort_code = errors::E_PAUSED, location = liquidation_executor::config)]
    fun test_execute_prefunded_while_paused_fails(aptos_framework: &signer) {
        setup_env(aptos_framework);
        let operator_addr = @0x1111;
        setup_config_with_operator(operator_addr);
        let admin = account::create_account_for_test(@liquidation_executor);
        config::set_pause(&admin, true);

        let operator = account::create_account_for_test(operator_addr);
        executor::execute_liquidation_prefunded(
            &operator,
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

    // ── Precondition: deadline check ─────────────────────────────────────────

    #[test(aptos_framework = @aptos_framework)]
    #[expected_failure(abort_code = errors::E_DEADLINE_EXPIRED, location = liquidation_executor::executor)]
    fun test_execute_prefunded_expired_deadline_fails(aptos_framework: &signer) {
        setup_env(aptos_framework);
        let operator_addr = @0x1111;
        setup_config_with_operator(operator_addr);

        let operator = account::create_account_for_test(operator_addr);
        timestamp::fast_forward_seconds(100);
        executor::execute_liquidation_prefunded(
            &operator,
            @0xDEAD,
            @0xAAA,
            @0xBBB,
            1000u256,
            0u8,
            900u256,
            100u256,
            50u64,  // deadline = 50s, now = 100s → expired
            vector::empty(),
        );
    }

    // ── Precondition: asset allowlist ─────────────────────────────────────────

    #[test(aptos_framework = @aptos_framework)]
    #[expected_failure(abort_code = errors::E_UNSUPPORTED_ASSET, location = liquidation_executor::config)]
    fun test_execute_prefunded_unsupported_asset_fails(aptos_framework: &signer) {
        setup_env(aptos_framework);
        let operator_addr = @0x1111;
        setup_config_with_operator(operator_addr);
        let admin = account::create_account_for_test(@liquidation_executor);
        config::set_supported_assets(&admin, vector[@0xAAA]);

        let operator = account::create_account_for_test(operator_addr);
        executor::execute_liquidation_prefunded(
            &operator,
            @0xDEAD,
            @0xCCC,  // unlisted
            @0xAAA,
            1000u256,
            0u8,
            900u256,
            100u256,
            valid_deadline(),
            vector::empty(),
        );
    }

    // ── Precondition: DEX allowlist ───────────────────────────────────────────

    #[test(aptos_framework = @aptos_framework)]
    #[expected_failure(abort_code = errors::E_UNSUPPORTED_DEX, location = liquidation_executor::config)]
    fun test_execute_prefunded_unsupported_dex_fails(aptos_framework: &signer) {
        setup_env(aptos_framework);
        let operator_addr = @0x1111;
        setup_config_with_operator(operator_addr);
        let admin = account::create_account_for_test(@liquidation_executor);
        config::set_supported_dex_ids(&admin, vector[0u8, 1u8]);

        let operator = account::create_account_for_test(operator_addr);
        executor::execute_liquidation_prefunded(
            &operator,
            @0xDEAD,
            @0xAAA,
            @0xBBB,
            1000u256,
            5u8,    // unlisted DEX ID
            900u256,
            100u256,
            valid_deadline(),
            vector::empty(),
        );
    }

    // ── execute_liquidation: flash_loan path preconditions ────────────────────

    #[test(aptos_framework = @aptos_framework)]
    #[expected_failure(abort_code = errors::E_NOT_OPERATOR, location = liquidation_executor::config)]
    fun test_execute_flash_non_operator_fails(aptos_framework: &signer) {
        setup_env(aptos_framework);
        setup_config_with_operator(@0x1111);
        let stranger = account::create_account_for_test(@0x9999);
        executor::execute_liquidation(
            &stranger,
            @0xDEAD,
            @0xAAA,
            @0xBBB,
            1000u256,
            true,
            @0xAAA,
            1000u256,
            0u8,
            900u256,
            100u256,
            valid_deadline(),
            vector::empty(),
        );
    }

    // TODO(要実装): execute_liquidation_prefunded のハッピーパステスト
    //               Aave liquidation_call と FA transfer のスタブが用意できたら追加する。
}
