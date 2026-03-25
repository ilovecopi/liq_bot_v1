/// Abort codes used throughout the liquidation_executor package.
/// All public so callers (tests, off-chain indexers) can reference them by name.
module liquidation_executor::errors {

    // ── Authorization / operational ──────────────────────────────────────────

    /// Caller is not the designated admin.
    const E_NOT_ADMIN: u64 = 1;

    /// Caller is not a registered operator.
    const E_NOT_OPERATOR: u64 = 2;

    /// The protocol is currently paused.
    const E_PAUSED: u64 = 3;

    /// Transaction deadline has already passed.
    const E_DEADLINE_EXPIRED: u64 = 4;

    // ── Configuration ────────────────────────────────────────────────────────

    /// Config resource has already been initialised.
    const E_ALREADY_INITIALIZED: u64 = 10;

    /// Config resource has not been initialised yet.
    const E_NOT_INITIALIZED: u64 = 11;

    /// Argument value is invalid (zero, out of range, …).
    const E_INVALID_ARGUMENT: u64 = 12;

    // ── Asset / DEX allowlists ───────────────────────────────────────────────

    /// The asset address is not on the supported-assets allowlist.
    const E_UNSUPPORTED_ASSET: u64 = 20;

    /// The DEX ID is not on the supported-dex allowlist.
    const E_UNSUPPORTED_DEX: u64 = 21;

    // ── Execution failures ───────────────────────────────────────────────────

    /// The Aave liquidation call did not succeed (balance unchanged or reverted).
    /// NOTE: Aave liquidation is a public entry fun and aborts internally on failure,
    ///       so this code may only be used in post-condition assertions.
    const E_LIQUIDATION_FAILED: u64 = 30;

    /// The DEX swap returned fewer tokens than min_out.
    const E_SWAP_INSUFFICIENT_OUTPUT: u64 = 31;

    /// Cannot cover flash loan principal + premium after execution.
    const E_CANNOT_REPAY_FLASH_LOAN: u64 = 32;

    /// Actual profit is below the caller-specified minimum.
    const E_INSUFFICIENT_PROFIT: u64 = 33;

    /// Flash loan amount is zero (would be rejected by Aave anyway).
    const E_ZERO_FLASH_LOAN_AMOUNT: u64 = 34;

    // ── Accessors (public so tests / external modules can read codes) ────────

    public fun not_admin(): u64                { E_NOT_ADMIN }
    public fun not_operator(): u64             { E_NOT_OPERATOR }
    public fun paused(): u64                   { E_PAUSED }
    public fun deadline_expired(): u64         { E_DEADLINE_EXPIRED }
    public fun already_initialized(): u64      { E_ALREADY_INITIALIZED }
    public fun not_initialized(): u64          { E_NOT_INITIALIZED }
    public fun invalid_argument(): u64         { E_INVALID_ARGUMENT }
    public fun unsupported_asset(): u64        { E_UNSUPPORTED_ASSET }
    public fun unsupported_dex(): u64          { E_UNSUPPORTED_DEX }
    public fun liquidation_failed(): u64       { E_LIQUIDATION_FAILED }
    public fun swap_insufficient_output(): u64 { E_SWAP_INSUFFICIENT_OUTPUT }
    public fun cannot_repay_flash_loan(): u64  { E_CANNOT_REPAY_FLASH_LOAN }
    public fun insufficient_profit(): u64      { E_INSUFFICIENT_PROFIT }
    public fun zero_flash_loan_amount(): u64   { E_ZERO_FLASH_LOAN_AMOUNT }
}
