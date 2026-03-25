// Unit tests for config.move.
// Tests config lifecycle, operator management, pause, and allowlists.
// These tests do NOT depend on Aave or real DEX - they test local config logic only.
#[test_only]
module liquidation_executor::config_tests {
    use std::vector;
    use aptos_framework::account;

    use liquidation_executor::config;
    use liquidation_executor::errors;

    // ── Test helpers ─────────────────────────────────────────────────────────

    // In dev mode @liquidation_executor = 0xCAFE.
    // init_config stores Config at the caller's address, which must equal @liquidation_executor.
    fun setup_admin(): signer {
        account::create_account_for_test(@liquidation_executor)
    }

    fun setup_with_admin(): signer {
        let admin = setup_admin();
        config::init_config(
            &admin,
            @0xBEEF,
            vector::empty<address>(),
        );
        admin
    }

    // ── init_config ───────────────────────────────────────────────────────────

    #[test]
    fun test_init_config_ok() {
        let admin = setup_admin();
        config::init_config(&admin, @0xBEEF, vector::empty());
        assert!(config::is_initialized(), 0);
        assert!(config::get_admin() == @liquidation_executor, 1);
        assert!(config::get_treasury() == @0xBEEF, 2);
        assert!(!config::is_paused(), 3);
    }

    #[test]
    #[expected_failure(abort_code = errors::E_ALREADY_INITIALIZED, location = liquidation_executor::config)]
    fun test_init_config_double_init_fails() {
        let admin = setup_with_admin();
        config::init_config(&admin, @0xBEEF, vector::empty());
    }

    #[test]
    #[expected_failure(abort_code = errors::E_INVALID_ARGUMENT, location = liquidation_executor::config)]
    fun test_init_config_zero_treasury_fails() {
        let admin = setup_admin();
        config::init_config(&admin, @0x0, vector::empty());
    }

    // ── set_pause ─────────────────────────────────────────────────────────────

    #[test]
    fun test_set_pause_by_admin_ok() {
        let admin = setup_with_admin();
        config::set_pause(&admin, true);
        assert!(config::is_paused(), 0);
        config::set_pause(&admin, false);
        assert!(!config::is_paused(), 1);
    }

    #[test]
    #[expected_failure(abort_code = errors::E_NOT_ADMIN, location = liquidation_executor::config)]
    fun test_set_pause_by_non_admin_fails() {
        setup_with_admin();
        let stranger = account::create_account_for_test(@0x9999);
        config::set_pause(&stranger, true);
    }

    // ── operator management ───────────────────────────────────────────────────

    #[test]
    fun test_add_remove_operator_ok() {
        let admin = setup_with_admin();
        let op = @0x1234;

        assert!(!config::is_operator(op), 0);
        config::add_operator(&admin, op);
        assert!(config::is_operator(op), 1);
        config::remove_operator(&admin, op);
        assert!(!config::is_operator(op), 2);
    }

    #[test]
    fun test_add_operator_idempotent() {
        let admin = setup_with_admin();
        config::add_operator(&admin, @0x1234);
        config::add_operator(&admin, @0x1234);
        assert!(config::is_operator(@0x1234), 0);
    }

    #[test]
    #[expected_failure(abort_code = errors::E_NOT_ADMIN, location = liquidation_executor::config)]
    fun test_add_operator_by_non_admin_fails() {
        setup_with_admin();
        let stranger = account::create_account_for_test(@0x9999);
        config::add_operator(&stranger, @0x1234);
    }

    // ── assert_operator / assert_not_paused ──────────────────────────────────

    #[test]
    #[expected_failure(abort_code = errors::E_NOT_OPERATOR, location = liquidation_executor::config)]
    fun test_assert_operator_fails_for_non_operator() {
        setup_with_admin();
        config::assert_operator(@0xDEAD);
    }

    #[test]
    #[expected_failure(abort_code = errors::E_PAUSED, location = liquidation_executor::config)]
    fun test_assert_not_paused_fails_when_paused() {
        let admin = setup_with_admin();
        config::set_pause(&admin, true);
        config::assert_not_paused();
    }

    // ── asset allowlist ───────────────────────────────────────────────────────

    #[test]
    fun test_asset_allowlist_disabled_by_default() {
        setup_with_admin();
        config::assert_supported_asset(@0xABC);
        config::assert_supported_asset(@0xDEF);
    }

    #[test]
    fun test_asset_allowlist_enabled_allowed_asset_ok() {
        let admin = setup_with_admin();
        config::set_supported_assets(&admin, vector[@0xAAA, @0xBBB]);
        config::assert_supported_asset(@0xAAA);
    }

    #[test]
    #[expected_failure(abort_code = errors::E_UNSUPPORTED_ASSET, location = liquidation_executor::config)]
    fun test_asset_allowlist_enabled_unlisted_asset_fails() {
        let admin = setup_with_admin();
        config::set_supported_assets(&admin, vector[@0xAAA]);
        config::assert_supported_asset(@0xCCC);
    }

    #[test]
    fun test_asset_allowlist_cleared() {
        let admin = setup_with_admin();
        config::set_supported_assets(&admin, vector[@0xAAA]);
        config::set_supported_assets(&admin, vector::empty());
        config::assert_supported_asset(@0xCCC);
    }

    // ── dex id allowlist ──────────────────────────────────────────────────────

    #[test]
    fun test_dex_allowlist_disabled_by_default() {
        setup_with_admin();
        config::assert_supported_dex(0u8);
        config::assert_supported_dex(99u8);
    }

    #[test]
    #[expected_failure(abort_code = errors::E_UNSUPPORTED_DEX, location = liquidation_executor::config)]
    fun test_dex_allowlist_enabled_unlisted_dex_fails() {
        let admin = setup_with_admin();
        config::set_supported_dex_ids(&admin, vector[0u8, 1u8]);
        config::assert_supported_dex(5u8);
    }

    // ── treasury update ───────────────────────────────────────────────────────

    #[test]
    fun test_set_treasury_ok() {
        let admin = setup_with_admin();
        config::set_treasury(&admin, @0x9999);
        assert!(config::get_treasury() == @0x9999, 0);
    }

    #[test]
    #[expected_failure(abort_code = errors::E_INVALID_ARGUMENT, location = liquidation_executor::config)]
    fun test_set_treasury_zero_fails() {
        let admin = setup_with_admin();
        config::set_treasury(&admin, @0x0);
    }
}
