/// インテグレーションテスト
/// 主要な決定フローを検証する

use std::sync::Arc;

use liquidation_bot::{
    adapters::{
        aave_view::{AaveAccountData, MockAaveViewAdapter},
        indexer::{IndexedUser, MockIndexerAdapter},
        oracle::MockOracleAdapter,
    },
    domain::{QuoteRevalidationFailure, RiskConfig, WatchStatus, RAY},
    execution::{
        sender::{build_payload, build_payload_json},
        Deduplicator, PriorityQueue, UserLockManager,
    },
    services::{
        CandidateDetector, CooldownService, QuoteRevalidationResult, QuoteRevalidationService,
        SnapshotBuilder,
    },
    storage::{InMemoryCandidateRepository, InMemoryCooldownRepository},
    strategies::swap_planner::{DefaultDexAdapter, SwapPlanner},
};

use chrono::Utc;
use rust_decimal_macros::dec;
use uuid::Uuid;

fn make_mock_aave_view(user: &str, hf_bps: u128) -> Arc<MockAaveViewAdapter> {
    let account_data = AaveAccountData {
        total_collateral_base: 1_000_000_000,
        total_debt_base: 900_000_000,
        available_borrow_base: 0,
        current_liquidation_threshold: 8000,
        ltv: 7500,
        health_factor_ray: RAY * hf_bps / 100,
    };
    Arc::new(MockAaveViewAdapter::new().with_account_data(user.to_string(), account_data))
}

#[tokio::test]
async fn hfが実行閾値以下のユーザーが候補として検出される() {
    let user = "0xdeadbeef";
    let aave_view = make_mock_aave_view(user, 95); // HF = 0.95

    let indexer = Arc::new(MockIndexerAdapter::new(vec![IndexedUser {
        address: user.to_string(),
        last_active_at: None,
        has_debt: true,
    }]));

    let oracle = Arc::new(MockOracleAdapter::new());
    let snapshot_builder = SnapshotBuilder::new(aave_view.clone(), oracle.clone());
    let candidate_repo = Arc::new(InMemoryCandidateRepository::new());

    let detector = CandidateDetector::new(
        indexer,
        aave_view.clone(),
        snapshot_builder,
        candidate_repo.clone(),
        RiskConfig::default(),
    );

    let result = detector.scan_candidates().await.unwrap();

    assert_eq!(result.total_users_scanned, 1);
    assert_eq!(result.candidates.len(), 1);
    assert_eq!(result.candidates[0].user, user);
    assert!(result.candidates[0].hf_at_detection < dec!(1.0));
    assert!(matches!(result.candidates[0].status, WatchStatus::Candidate));
}

#[tokio::test]
async fn hfが実行閾値以上のユーザーは候補外() {
    let user = "0xhealthy";
    let aave_view = make_mock_aave_view(user, 115); // HF = 1.15

    let indexer = Arc::new(MockIndexerAdapter::new(vec![IndexedUser {
        address: user.to_string(),
        last_active_at: None,
        has_debt: true,
    }]));

    let oracle = Arc::new(MockOracleAdapter::new());
    let snapshot_builder = SnapshotBuilder::new(aave_view.clone(), oracle.clone());
    let candidate_repo = Arc::new(InMemoryCandidateRepository::new());

    let detector = CandidateDetector::new(
        indexer,
        aave_view.clone(),
        snapshot_builder,
        candidate_repo,
        RiskConfig::default(),
    );

    let result = detector.scan_candidates().await.unwrap();
    assert_eq!(result.total_users_scanned, 1);
    assert_eq!(result.candidates.len(), 0);
}

#[tokio::test]
async fn クールダウン中のユーザーは再試行されない() {
    let user = "0xcooldown_user";
    let cooldown_repo = Arc::new(InMemoryCooldownRepository::new());

    let cooldown_service = CooldownService::new(
        cooldown_repo,
        60,  // 60秒クールダウン
        120,
    );

    cooldown_service
        .set_execution_cooldown(&user.to_string(), "テスト")
        .await
        .unwrap();

    assert!(cooldown_service.is_in_cooldown(&user.to_string()).await);

    let remaining = cooldown_service.remaining_secs(&user.to_string()).await;
    assert!(remaining > 0);
    assert!(remaining <= 60);
}

#[tokio::test]
async fn 優先度キューが正しい順序でデキューする() {
    let queue = PriorityQueue::new(100);

    queue.enqueue(make_test_plan(dec!(5.0))).await.unwrap();
    queue.enqueue(make_test_plan(dec!(100.0))).await.unwrap();
    queue.enqueue(make_test_plan(dec!(50.0))).await.unwrap();

    assert_eq!(queue.len().await, 3);

    let (first, _) = queue.dequeue().await.unwrap();
    assert_eq!(first.priority_score, dec!(100.0));

    let (second, _) = queue.dequeue().await.unwrap();
    assert_eq!(second.priority_score, dec!(50.0));

    let (third, _) = queue.dequeue().await.unwrap();
    assert_eq!(third.priority_score, dec!(5.0));

    assert!(queue.is_empty().await);
}

fn make_test_plan(priority: rust_decimal::Decimal) -> liquidation_bot::domain::ExecutionPlan {
    use liquidation_bot::domain::{FlashLoanDecision, PlanStatus, ProfitEstimate};

    liquidation_bot::domain::ExecutionPlan {
        plan_id: Uuid::new_v4(),
        candidate_id: Uuid::new_v4(),
        user: "0xtest".to_string(),
        debt_asset: "USDC".to_string(),
        collateral_asset: "APT".to_string(),
        repay_amount_raw: 100_000_000,
        flash_loan: FlashLoanDecision::OwnFunds,
        profit_estimate: ProfitEstimate {
            estimate_id: Uuid::new_v4(),
            candidate_id: Uuid::new_v4(),
            collateral_asset: "APT".to_string(),
            debt_asset: "USDC".to_string(),
            repay_amount: dec!(100),
            collateral_received: dec!(10.5),    // 105 USD / $10 per APT
            collateral_received_usd: dec!(105),
            repay_cost_usd: dec!(100),
            bonus_usd: dec!(5),
            gas_cost_usd: dec!(1.2),
            flash_loan_fee_usd: dec!(0),
            slippage_cost_usd: dec!(0.525),
            swap_cost_usd: dec!(0.2625),
            net_profit_usd: dec!(3.0125),
            estimated_at: Utc::now(),
        },
        status: PlanStatus::Created,
        hf_at_detection: dec!(0.95),
        hf_at_preflight: None,
        created_at: Utc::now(),
        updated_at: Utc::now(),
        priority_score: priority,
        dex_id: 1u8,
        swap_params: br#"{"route":"direct"}"#.to_vec(),
        min_out: 99_000_000,
        min_profit_usd: dec!(1.0),
        min_profit_raw: 1_000_000,
        deadline: (Utc::now().timestamp() as u64) + 60,
    }
}

#[tokio::test]
async fn 重複除去が正しく機能する() {
    let deduplicator = Deduplicator::new();
    let user = "0xuser1".to_string();
    let plan_id = Uuid::new_v4();

    assert!(!deduplicator.has_active_plan(&user));

    deduplicator.register(user.clone(), plan_id);
    assert!(deduplicator.has_active_plan(&user));
    assert_eq!(deduplicator.get_active_plan_id(&user), Some(plan_id));

    deduplicator.unregister(&user);
    assert!(!deduplicator.has_active_plan(&user));
}

#[tokio::test]
async fn ユーザーロックが並行実行を防ぐ() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    let manager = Arc::new(UserLockManager::new());
    let counter = Arc::new(AtomicUsize::new(0));
    let max_concurrent = Arc::new(AtomicUsize::new(0));

    let mut handles = vec![];
    for _ in 0..10 {
        let m = manager.clone();
        let c = counter.clone();
        let mc = max_concurrent.clone();
        handles.push(tokio::spawn(async move {
            let _guard = m.lock(&"0xtest".to_string()).await;
            let current = c.fetch_add(1, Ordering::SeqCst) + 1;
            mc.fetch_max(current, Ordering::SeqCst);
            tokio::time::sleep(tokio::time::Duration::from_millis(5)).await;
            c.fetch_sub(1, Ordering::SeqCst);
        }));
    }

    for h in handles {
        h.await.unwrap();
    }

    assert_eq!(max_concurrent.load(Ordering::SeqCst), 1);
}

// ============================================================
// swap_planner テスト
// ============================================================

#[test]
fn スワッププランナーがdex_idとmin_outを正しく出力する() {
    // dex_id は u8（オンチェーン ABI に合わせた型）
    let planner = SwapPlanner::new(
        Box::new(DefaultDexAdapter::new(7u8)),
        RiskConfig::default(),
        60,
    );

    // APT → USDC: APT @ $10、USDC @ $1、売却量 = 105_000_000 raw (1.05 APT)
    let result = planner.plan(
        &"APT".to_string(),
        &"USDC".to_string(),
        105_000_000u128,
        dec!(10.0),
        dec!(1.0),
    );

    assert!(result.is_ok());
    let plan = result.unwrap();
    assert_eq!(plan.dex_id, 7u8, "dex_id は u8");
    // expected_out = 105_000_000 * 10 / 1 = 1_050_000_000
    // min_out = 1_050_000_000 * (1 - 50/10000) = 1_044_750_000
    assert!(plan.min_out < 1_050_000_000, "min_out がスリッページ控除後");
    assert!(plan.min_out > 0);
    let now_u64 = Utc::now().timestamp() as u64;
    assert!(plan.deadline > now_u64, "deadline は u64 秒単位で未来");

    // swap_params は不透明バイト列（Vec<u8>）
    assert!(!plan.swap_params.is_empty(), "swap_params が空でない");
    // プレースホルダー実装は JSON バイト列を返す
    let parsed: serde_json::Value =
        serde_json::from_slice(&plan.swap_params).expect("プレースホルダーは JSON バイト");
    assert_eq!(parsed["route"], "direct");
}

// ============================================================
// sender ペイロード構築テスト
// ============================================================

const TEST_MODULE_ADDRESS: &str = "0xcafe0000000000000000000000000000000000000000000000000000000000cafe";

#[test]
fn 送信ペイロードがオンチェーンabiに完全準拠する() {
    let plan = make_test_plan(dec!(5.0));
    let payload = build_payload(&plan, TEST_MODULE_ADDRESS);

    // エントリ関数の形式確認: "<module_address>::executor::execute_liquidation"
    assert!(payload.function.contains(TEST_MODULE_ADDRESS));
    assert!(payload.function.contains("executor"));
    assert!(payload.function.contains("execute_liquidation"));

    // 型引数: execute_liquidation にジェネリクスはないため空
    assert_eq!(payload.type_args.len(), 0, "executor::execute_liquidation に型引数なし");

    // 関数引数: ABI 順序通り 12 引数
    assert_eq!(payload.args.len(), 12, "ABI は引数 12 個");

    // args[0]: target_user: address
    assert_eq!(payload.args[0], "0xtest");
    // args[1]: debt_asset: address (FA metadata)
    assert_eq!(payload.args[1], "USDC");
    // args[2]: collateral_asset: address (FA metadata)
    assert_eq!(payload.args[2], "APT");
    // args[3]: debt_to_cover: u256 (decimal string)
    assert_eq!(payload.args[3], "100000000");
    // args[4]: use_flash_loan: bool
    assert_eq!(payload.args[4], false, "OwnFunds なので false");
    // args[5]: flash_loan_asset: address
    assert!(payload.args[5].is_string());
    // args[6]: flash_loan_amount: u256 (decimal string, 0 when not using)
    assert_eq!(payload.args[6], "0");
    // args[7]: dex_id: u8 (number)
    assert_eq!(payload.args[7], 1u8);
    // args[8]: min_out: u256 (decimal string)
    assert_eq!(payload.args[8], "99000000");
    // args[9]: min_profit: u256 (decimal string)
    assert_eq!(payload.args[9], "1000000");
    // args[10]: deadline: u64 (number)
    assert!(payload.args[10].is_number(), "deadline は u64 数値");
    // args[11]: swap_params: vector<u8> (hex string "0x...")
    let swap_params_hex = payload.args[11].as_str().unwrap();
    assert!(swap_params_hex.starts_with("0x"), "swap_params は 0x hex 形式");
    assert!(swap_params_hex.len() > 2, "hex が空でない");
}

#[test]
fn フラッシュローン使用時にuse_flash_loanがtrueになる() {
    use liquidation_bot::domain::FlashLoanDecision;

    let mut plan = make_test_plan(dec!(5.0));
    plan.flash_loan = FlashLoanDecision::Use {
        provider: "Aave".to_string(),
        fee_bps: 9,
    };
    plan.repay_amount_raw = 50_000_000;

    let payload = build_payload(&plan, TEST_MODULE_ADDRESS);

    // args[4]: use_flash_loan = true
    assert_eq!(payload.args[4], true);
    // args[5]: flash_loan_asset = debt_asset (USDC)
    assert_eq!(payload.args[5], "USDC");
    // args[6]: flash_loan_amount = repay_amount_raw
    assert_eq!(payload.args[6], "50000000");
}

#[test]
fn ペイロードjsonが有効な形式で出力される() {
    let plan = make_test_plan(dec!(5.0));
    let json_str = build_payload_json(&plan, TEST_MODULE_ADDRESS);
    let parsed: serde_json::Value =
        serde_json::from_str(&json_str).expect("有効なJSONペイロード");
    assert!(parsed["function"].is_string());
    assert!(parsed["type_args"].is_array());
    assert_eq!(parsed["type_args"].as_array().unwrap().len(), 0, "型引数なし");
    assert!(parsed["args"].is_array());
    assert_eq!(parsed["args"].as_array().unwrap().len(), 12, "引数 12 個");
}

// ============================================================
// quote_revalidation テスト
// ============================================================

#[tokio::test]
async fn クォート再検証が期限切れプランを拒否する() {
    let oracle = Arc::new(MockOracleAdapter::new());
    let service = QuoteRevalidationService::new(oracle);

    let mut plan = make_test_plan(dec!(5.0));
    // deadline は u64 秒（on-chain ABI と同一セマンティクス）
    plan.deadline = (Utc::now().timestamp() as u64).saturating_sub(5); // 過去の期限

    let result = service.revalidate(&plan).await.unwrap();
    assert!(matches!(
        result,
        QuoteRevalidationResult::Invalid {
            reason: QuoteRevalidationFailure::DeadlineExpired { .. }
        }
    ));
}

#[tokio::test]
async fn クォート再検証が担保価値暴落を検出する() {
    // APT @ $0.1（暴落）: 担保受取量では flash loan 返済に足りない
    let oracle = Arc::new(
        MockOracleAdapter::new()
            .with_price("APT".to_string(), dec!(0.1))
            .with_price("USDC".to_string(), dec!(1.0)),
    );
    let service = QuoteRevalidationService::new(oracle);

    let plan = make_test_plan(dec!(5.0));
    // plan: collateral_received = 10.5 APT, repay_amount = 100 USDC
    // current_collateral_usd = 10.5 * 0.1 = $1.05 < repay $100 → 出力不足

    let result = service.revalidate(&plan).await.unwrap();
    assert!(matches!(
        result,
        QuoteRevalidationResult::Invalid {
            reason: QuoteRevalidationFailure::OutputBelowMinOut { .. }
        }
    ));
}

#[tokio::test]
async fn クォート再検証が利益不足を検出する() {
    // APT @ $9.8（微下落）: 担保価値は返済を上回るが利益は min_profit を下回る
    let oracle = Arc::new(
        MockOracleAdapter::new()
            .with_price("APT".to_string(), dec!(9.8))
            .with_price("USDC".to_string(), dec!(1.0)),
    );
    let service = QuoteRevalidationService::new(oracle);

    let mut plan = make_test_plan(dec!(5.0));
    plan.min_profit_usd = dec!(5.0); // 要求利益を高く設定して確実に失敗させる

    let result = service.revalidate(&plan).await.unwrap();
    assert!(matches!(
        result,
        QuoteRevalidationResult::Invalid {
            reason: QuoteRevalidationFailure::ProfitBelowMinProfit { .. }
        }
    ));
}

#[tokio::test]
async fn クォート再検証が価格維持時に通過する() {
    // APT @ $10（変化なし）、USDC @ $1
    let oracle = Arc::new(
        MockOracleAdapter::new()
            .with_price("APT".to_string(), dec!(10.0))
            .with_price("USDC".to_string(), dec!(1.0)),
    );
    let service = QuoteRevalidationService::new(oracle);

    let plan = make_test_plan(dec!(5.0));
    // plan: collateral 10.5 APT @ $10 = $105、repay 100 USDC @ $1 = $100
    // gross = $5、fixed_costs ≈ $1.99、net ≈ $3 > min_profit $1.0 → 通過

    let result = service.revalidate(&plan).await.unwrap();
    assert!(matches!(result, QuoteRevalidationResult::Valid));
}

// ============================================================
// 既存テスト継続
// ============================================================

/// is_stale() が captured_at 基準で正しく動作することを確認
#[tokio::test]
async fn ポジション鮮度チェックが正しく動作する() {
    use liquidation_bot::domain::UserPosition;

    let recent_position = UserPosition {
        id: Uuid::new_v4(),
        user: "0xtest".to_string(),
        reserves: vec![],
        health_factor: dec!(1.0),
        total_collateral_usd: dec!(100),
        total_debt_usd: dec!(90),
        liquidatable_collateral_usd: dec!(100),
        captured_at: Utc::now(),
        build_elapsed_secs: 0,
    };

    assert!(!recent_position.is_stale(60));

    let old_position = UserPosition {
        captured_at: Utc::now() - chrono::Duration::seconds(120),
        ..recent_position
    };

    assert!(old_position.is_stale(60));
}
