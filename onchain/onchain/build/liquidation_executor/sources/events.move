/// On-chain event structs emitted during liquidation execution.
///
/// Design note (アーキテクチャ上の注意):
///   Move の abort セマンティクスでは、abort が発生するとトランザクション全体がロールバック
///   されるため、失敗イベントはチェーン上に残らない。
///   したがって "LiquidationFailed" 等の失敗イベントは実装していない。
///   失敗の原因はトランザクションの revert reason (abort code) として off-chain で取得できる。
module liquidation_executor::events {
    // ── Config lifecycle ─────────────────────────────────────────────────────

    #[event]
    /// Emitted once when init_config is called.
    struct ConfigInitialized has store, drop {
        admin:    address,
        treasury: address,
    }

    #[event]
    /// Emitted whenever an operator is added or removed.
    struct OperatorUpdated has store, drop {
        operator: address,
        /// true = added, false = removed
        added:    bool,
        by_admin: address,
    }

    #[event]
    /// Emitted when the pause state changes.
    struct PauseUpdated has store, drop {
        paused:   bool,
        by_admin: address,
    }

    #[event]
    /// Emitted when the treasury address is updated.
    struct TreasuryUpdated has store, drop {
        old_treasury: address,
        new_treasury: address,
        by_admin:     address,
    }

    // ── Execution lifecycle ──────────────────────────────────────────────────

    #[event]
    /// Emitted at the start of execute_liquidation / execute_liquidation_prefunded,
    /// before any external calls, to facilitate off-chain tracking.
    struct LiquidationStarted has store, drop {
        operator:         address,
        target_user:      address,
        debt_asset:       address,
        collateral_asset: address,
        debt_to_cover:    u256,
        use_flash_loan:   bool,
    }

    #[event]
    /// Emitted after the Aave liquidation call completes successfully.
    struct LiquidationSucceeded has store, drop {
        operator:                    address,
        target_user:                 address,
        debt_asset:                  address,
        collateral_asset:            address,
        debt_to_cover:               u256,
        // TODO(要確認): liquidation_call が collateral 受取量を返さないため、
        //               現時点では balance diff で計算する必要がある。
        //               確定したら collateral_received: u256 フィールドを追加する。
        use_flash_loan:              bool,
    }

    #[event]
    /// Emitted after profit is transferred to the treasury.
    struct ProfitTransferred has store, drop {
        treasury:      address,
        asset:         address,
        profit_amount: u256,
    }

    // ── Emit helpers ─────────────────────────────────────────────────────────

    public fun emit_config_initialized(admin: address, treasury: address) {
        0x1::event::emit(ConfigInitialized { admin, treasury });
    }

    public fun emit_operator_updated(operator: address, added: bool, by_admin: address) {
        0x1::event::emit(OperatorUpdated { operator, added, by_admin });
    }

    public fun emit_pause_updated(paused: bool, by_admin: address) {
        0x1::event::emit(PauseUpdated { paused, by_admin });
    }

    public fun emit_treasury_updated(old_treasury: address, new_treasury: address, by_admin: address) {
        0x1::event::emit(TreasuryUpdated { old_treasury, new_treasury, by_admin });
    }

    public fun emit_liquidation_started(
        operator: address,
        target_user: address,
        debt_asset: address,
        collateral_asset: address,
        debt_to_cover: u256,
        use_flash_loan: bool,
    ) {
        0x1::event::emit(LiquidationStarted {
            operator,
            target_user,
            debt_asset,
            collateral_asset,
            debt_to_cover,
            use_flash_loan,
        });
    }

    public fun emit_liquidation_succeeded(
        operator: address,
        target_user: address,
        debt_asset: address,
        collateral_asset: address,
        debt_to_cover: u256,
        use_flash_loan: bool,
    ) {
        0x1::event::emit(LiquidationSucceeded {
            operator,
            target_user,
            debt_asset,
            collateral_asset,
            debt_to_cover,
            use_flash_loan,
        });
    }

    public fun emit_profit_transferred(treasury: address, asset: address, profit_amount: u256) {
        0x1::event::emit(ProfitTransferred { treasury, asset, profit_amount });
    }
}
