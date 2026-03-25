/// Aave on Aptos 清算監視ボット
/// エントリポイント・依存性の組み立て

use anyhow::{Context, Result};
use std::sync::Arc;

use liquidation_bot::{
    adapters::{
        AaveViewAdapter, FullnodeAdapter, IndexerAdapter, OracleAdapter,
    },
    config::BotConfig,
    domain::RiskConfig,
    execution::{
        plan_builder::PlanBuilderConfig,
        AptosSender, Deduplicator, DryRunSender, Orchestrator, OrchestratorConfig, PlanBuilder,
        PriorityQueue, SenderPort, UserLockManager,
    },
    observability::{init_logging, Metrics},
    services::{
        CandidateDetector, CooldownService, QuoteRevalidationService, RevalidationService,
        SnapshotBuilder,
    },
    storage::{
        InMemoryAttemptRepository, InMemoryCandidateRepository, InMemoryCooldownRepository,
        InMemoryPlanRepository, InMemorySnapshotRepository,
    },
};

/// コマンドライン引数から --config <path> を取得する
fn parse_config_path() -> Option<std::path::PathBuf> {
    let args: Vec<String> = std::env::args().collect();
    let mut iter = args.iter().peekable();
    while let Some(arg) = iter.next() {
        if arg == "--config" {
            if let Some(path) = iter.next() {
                return Some(std::path::PathBuf::from(path));
            }
        }
    }
    None
}

#[tokio::main]
async fn main() -> Result<()> {
    // 設定読み込み（--config <path> または環境変数 BOT__ のみ）
    let config_path = parse_config_path();
    let config = BotConfig::load(config_path).context("設定読み込み失敗")?;

    // ロギング初期化
    init_logging(&config.observability.log_level, config.observability.json_logs)?;

    tracing::info!(
        dry_run = config.execution.dry_run,
        simulation_mode = config.execution.simulation_mode,
        poll_interval_secs = config.polling.poll_interval_secs,
        hf_watch = %config.thresholds.hf_watch,
        hf_execute = %config.thresholds.hf_execute,
        "ボット設定を読み込みました"
    );

    // リスク設定
    let risk_config = RiskConfig {
        hf_watch_threshold: config.thresholds.hf_watch,
        hf_execute_threshold: config.thresholds.hf_execute,
        min_profit_usd: config.thresholds.min_expected_profit_usd,
        gas_buffer_multiplier: config.execution.gas_buffer_multiplier,
        slippage_buffer_bps: config.execution.slippage_buffer_bps,
        flash_loan_fee_bps: config.execution.flash_loan_fee_bps,
        dex_fee_bps: 25, // LiquidSwap 等の標準値 0.25%
        max_liquidation_ratio: rust_decimal::Decimal::new(50, 2),
    };

    // ストレージ（インメモリ MVP）
    let candidate_repo = Arc::new(InMemoryCandidateRepository::new());
    let snapshot_repo = Arc::new(InMemorySnapshotRepository::new());
    let plan_repo = Arc::new(InMemoryPlanRepository::new());
    let attempt_repo = Arc::new(InMemoryAttemptRepository::new());
    let cooldown_repo = Arc::new(InMemoryCooldownRepository::new());

    // フルノードアダプター（AaveView・Oracle の基盤）
    let fullnode = Arc::new(
        FullnodeAdapter::new(
            config.rpc.fullnode_url.clone(),
            config.rpc.timeout_secs,
        )
        .context("FullnodeAdapter 初期化失敗")?,
    );

    // アダプター（実装）
    let indexer = Arc::new(
        IndexerAdapter::new(
            config.indexer.graphql_url.clone(),
            config.indexer.api_key.clone(),
            config.indexer.timeout_secs,
        )
        .context("IndexerAdapter 初期化失敗")?,
    );
    let aave_view = Arc::new(AaveViewAdapter::new(
        fullnode.clone(),
        config.onchain.aave_pool_address.clone(),
    ));
    let oracle = Arc::new(OracleAdapter::new(
        fullnode.clone(),
        config.onchain.oracle_address.clone(),
    ));

    // サービス構築
    let snapshot_builder = SnapshotBuilder::new(aave_view.clone(), oracle.clone());

    let candidate_detector = Arc::new(CandidateDetector::new(
        indexer,
        aave_view.clone(),
        snapshot_builder,
        candidate_repo.clone(),
        risk_config.clone(),
    ));

    let revalidation = Arc::new(RevalidationService::new(
        aave_view.clone(),
        risk_config.clone(),
        config.polling.stale_data_threshold_secs,
    ));

    let cooldown_service = Arc::new(CooldownService::new(
        cooldown_repo,
        config.cooldown.per_user_cooldown_secs,
        config.cooldown.failure_cooldown_secs,
    ));

    let quote_revalidation = Arc::new(QuoteRevalidationService::new(oracle.clone()));

    let plan_builder = Arc::new(PlanBuilder::new(
        oracle.clone(),
        plan_repo.clone(),
        risk_config.clone(),
        PlanBuilderConfig {
            available_own_funds_usd: rust_decimal::Decimal::ZERO,
            flash_loan_provider: "Aave".to_string(),
            flash_loan_available: true,
            gas_cost_usd: rust_decimal::Decimal::new(1, 0),
            dex_id: 0u8,
            swap_deadline_secs: 60,
        },
    ));

    let priority_queue = Arc::new(PriorityQueue::new(1000));
    let deduplicator = Arc::new(Deduplicator::new());
    let user_lock_manager = Arc::new(UserLockManager::new());

    // 送信者: dry_run=false なら AptosSender（実送信）、true なら DryRunSender
    let sender: Arc<dyn SenderPort> = if config.execution.dry_run {
        tracing::info!("【ドライランモード】dry_run=true: TX は送信されません");
        Arc::new(DryRunSender::new(config.onchain.module_address.clone()))
    } else {
        tracing::info!("【本番モード】dry_run=false: Aptos TX を実際に送信します");
        Arc::new(
            AptosSender::new(
                config.rpc.fullnode_url.clone(),
                config.rpc.timeout_secs,
                config.signer.account_address.clone(),
                &config.signer.private_key_hex,
                config.onchain.module_address.clone(),
                config.onchain.max_gas_amount,
                config.onchain.gas_unit_price,
                config.onchain.tx_expiry_secs,
            )
            .context("AptosSender 初期化失敗")?,
        )
    };

    // メトリクス
    let metrics = Metrics::new();

    // オーケストレーター構築
    let orch_config = OrchestratorConfig {
        poll_interval_secs: config.polling.poll_interval_secs,
        max_concurrent_executions: config.execution.max_concurrent_executions,
        dry_run: config.execution.dry_run,
        min_profit_usd: config.thresholds.min_expected_profit_usd,
    };

    let orchestrator = Orchestrator::new(
        candidate_detector,
        revalidation,
        quote_revalidation,
        plan_builder,
        cooldown_service,
        priority_queue,
        deduplicator,
        user_lock_manager,
        sender,
        plan_repo,
        attempt_repo,
        snapshot_repo,
        metrics,
        orch_config,
    );

    tracing::info!("清算監視ループを開始します");
    orchestrator.run().await?;

    Ok(())
}
