/// Protocol configuration and access-control resource.
///
/// Config は常に @liquidation_executor アドレスに格納される。
/// admin-only 関数は caller が cfg.admin と一致するかチェックする。
module liquidation_executor::config {
    use std::signer;
    use std::vector;
    use std::option::{Self, Option};

    use liquidation_executor::errors;
    use liquidation_executor::events;

    // ── Resource ─────────────────────────────────────────────────────────────

    struct Config has key {
        admin:             address,
        operators:         vector<address>,
        treasury:          address,
        paused:            bool,
        /// None = すべての資産を許可; Some(list) = 厳密な許可リスト
        supported_assets:  Option<vector<address>>,
        /// None = すべての DEX ID を許可; Some(list) = 厳密な許可リスト
        supported_dex_ids: Option<vector<u8>>,
    }

    // ── Initialisation ───────────────────────────────────────────────────────

    /// 一度だけ呼び出す。呼び出し元が admin になる。
    /// Config は @liquidation_executor アドレスに格納される。
    public entry fun init_config(
        admin: &signer,
        treasury: address,
        initial_operators: vector<address>,
    ) {
        let admin_addr = signer::address_of(admin);
        assert!(!exists<Config>(admin_addr), errors::already_initialized());
        assert!(treasury != @0x0, errors::invalid_argument());

        move_to(admin, Config {
            admin: admin_addr,
            operators: initial_operators,
            treasury,
            paused: false,
            supported_assets: option::none(),
            supported_dex_ids: option::none(),
        });

        events::emit_config_initialized(admin_addr, treasury);
    }

    // ── Admin: pause ─────────────────────────────────────────────────────────

    public entry fun set_pause(caller: &signer, paused: bool) acquires Config {
        let cfg = borrow_global_mut<Config>(@liquidation_executor);
        assert!(cfg.admin == signer::address_of(caller), errors::not_admin());
        cfg.paused = paused;
        events::emit_pause_updated(paused, signer::address_of(caller));
    }

    // ── Admin: treasury ──────────────────────────────────────────────────────

    public entry fun set_treasury(caller: &signer, new_treasury: address) acquires Config {
        assert!(new_treasury != @0x0, errors::invalid_argument());
        let cfg = borrow_global_mut<Config>(@liquidation_executor);
        assert!(cfg.admin == signer::address_of(caller), errors::not_admin());
        let old = cfg.treasury;
        cfg.treasury = new_treasury;
        events::emit_treasury_updated(old, new_treasury, signer::address_of(caller));
    }

    // ── Admin: operators ─────────────────────────────────────────────────────

    public entry fun add_operator(caller: &signer, operator: address) acquires Config {
        let cfg = borrow_global_mut<Config>(@liquidation_executor);
        assert!(cfg.admin == signer::address_of(caller), errors::not_admin());
        if (!vector::contains(&cfg.operators, &operator)) {
            vector::push_back(&mut cfg.operators, operator);
        };
        events::emit_operator_updated(operator, true, signer::address_of(caller));
    }

    public entry fun remove_operator(caller: &signer, operator: address) acquires Config {
        let cfg = borrow_global_mut<Config>(@liquidation_executor);
        assert!(cfg.admin == signer::address_of(caller), errors::not_admin());
        let (found, idx) = vector::index_of(&cfg.operators, &operator);
        if (found) {
            vector::remove(&mut cfg.operators, idx);
        };
        events::emit_operator_updated(operator, false, signer::address_of(caller));
    }

    // ── Admin: allowlists ─────────────────────────────────────────────────────

    /// 空リストを渡すと許可リストを無効化 (全資産許可に戻す)。
    public entry fun set_supported_assets(
        caller: &signer,
        assets: vector<address>,
    ) acquires Config {
        let cfg = borrow_global_mut<Config>(@liquidation_executor);
        assert!(cfg.admin == signer::address_of(caller), errors::not_admin());
        if (vector::is_empty(&assets)) {
            cfg.supported_assets = option::none();
        } else {
            cfg.supported_assets = option::some(assets);
        };
    }

    public entry fun set_supported_dex_ids(
        caller: &signer,
        ids: vector<u8>,
    ) acquires Config {
        let cfg = borrow_global_mut<Config>(@liquidation_executor);
        assert!(cfg.admin == signer::address_of(caller), errors::not_admin());
        if (vector::is_empty(&ids)) {
            cfg.supported_dex_ids = option::none();
        } else {
            cfg.supported_dex_ids = option::some(ids);
        };
    }

    // ── Assertion helpers (executor から呼ばれる) ─────────────────────────────

    public fun assert_operator(caller: address) acquires Config {
        let cfg = borrow_global<Config>(@liquidation_executor);
        assert!(
            vector::contains(&cfg.operators, &caller),
            errors::not_operator()
        );
    }

    public fun assert_not_paused() acquires Config {
        let cfg = borrow_global<Config>(@liquidation_executor);
        assert!(!cfg.paused, errors::paused());
    }

    public fun assert_supported_asset(asset: address) acquires Config {
        let cfg = borrow_global<Config>(@liquidation_executor);
        if (option::is_some(&cfg.supported_assets)) {
            let list = option::borrow(&cfg.supported_assets);
            assert!(vector::contains(list, &asset), errors::unsupported_asset());
        };
    }

    public fun assert_supported_dex(dex_id: u8) acquires Config {
        let cfg = borrow_global<Config>(@liquidation_executor);
        if (option::is_some(&cfg.supported_dex_ids)) {
            let list = option::borrow(&cfg.supported_dex_ids);
            assert!(vector::contains(list, &dex_id), errors::unsupported_dex());
        };
    }

    // ── Getters ───────────────────────────────────────────────────────────────

    #[view]
    public fun is_initialized(): bool {
        exists<Config>(@liquidation_executor)
    }

    #[view]
    public fun get_admin(): address acquires Config {
        borrow_global<Config>(@liquidation_executor).admin
    }

    #[view]
    public fun get_treasury(): address acquires Config {
        borrow_global<Config>(@liquidation_executor).treasury
    }

    #[view]
    public fun is_paused(): bool acquires Config {
        borrow_global<Config>(@liquidation_executor).paused
    }

    #[view]
    public fun is_operator(addr: address): bool acquires Config {
        let cfg = borrow_global<Config>(@liquidation_executor);
        vector::contains(&cfg.operators, &addr)
    }
}
