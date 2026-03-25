/// 実行オーケストレーター
/// 監視ループ全体の制御フロー

use anyhow::Result;
use chrono::Utc;
use std::sync::Arc;
use uuid::Uuid;

use crate::domain::{PlanStatus, TxAttempt};
use crate::execution::{
    Deduplicator, PlanBuilder, PriorityQueue, SenderPort, UserLockManager,
};
use crate::observability::logging::{log_target, ExecutionLogFields};
use crate::observability::Metrics;
use crate::services::{
    CandidateDetector, CooldownService, QuoteRevalidationResult, QuoteRevalidationService,
    RevalidationService, ScanResult,
};
use crate::storage::{AttemptRepository, PlanRepository, SnapshotRepository};

/// オーケストレーター設定
pub struct OrchestratorConfig {
    pub poll_interval_secs: u64,
    pub max_concurrent_executions: usize,
    pub dry_run: bool,
    pub min_profit_usd: rust_decimal::Decimal,
}

/// 実行オーケストレーター
pub struct Orchestrator {
    candidate_detector: Arc<CandidateDetector>,
    revalidation: Arc<RevalidationService>,
    quote_revalidation: Arc<QuoteRevalidationService>,
    plan_builder: Arc<PlanBuilder>,
    cooldown_service: Arc<CooldownService>,
    priority_queue: Arc<PriorityQueue>,
    deduplicator: Arc<Deduplicator>,
    user_lock_manager: Arc<UserLockManager>,
    sender: Arc<dyn SenderPort>,
    plan_repo: Arc<dyn PlanRepository>,
    attempt_repo: Arc<dyn AttemptRepository>,
    snapshot_repo: Arc<dyn SnapshotRepository>,
    metrics: Arc<Metrics>,
    config: OrchestratorConfig,
}

impl Orchestrator {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        candidate_detector: Arc<CandidateDetector>,
        revalidation: Arc<RevalidationService>,
        quote_revalidation: Arc<QuoteRevalidationService>,
        plan_builder: Arc<PlanBuilder>,
        cooldown_service: Arc<CooldownService>,
        priority_queue: Arc<PriorityQueue>,
        deduplicator: Arc<Deduplicator>,
        user_lock_manager: Arc<UserLockManager>,
        sender: Arc<dyn SenderPort>,
        plan_repo: Arc<dyn PlanRepository>,
        attempt_repo: Arc<dyn AttemptRepository>,
        snapshot_repo: Arc<dyn SnapshotRepository>,
        metrics: Arc<Metrics>,
        config: OrchestratorConfig,
    ) -> Self {
        Self {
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
            config,
        }
    }

    /// メイン監視ループを開始
    pub async fn run(&self) -> Result<()> {
        tracing::info!(
            poll_interval_secs = self.config.poll_interval_secs,
            dry_run = self.config.dry_run,
            "清算監視ボット起動"
        );

        loop {
            self.metrics.increment_poll_cycles();
            let cycle_start = std::time::Instant::now();

            if let Err(e) = self.run_cycle().await {
                tracing::error!(
                    target: log_target::ERROR,
                    error = %e,
                    "ポーリングサイクルでエラー発生"
                );
            }

            self.metrics.log_summary();

            let elapsed = cycle_start.elapsed();
            let interval = std::time::Duration::from_secs(self.config.poll_interval_secs);

            if elapsed < interval {
                tokio::time::sleep(interval - elapsed).await;
            }
        }
    }

    /// 1サイクルの実行
    async fn run_cycle(&self) -> Result<()> {
        // 1. 候補スキャン
        let ScanResult { candidates, total_users_scanned } =
            self.candidate_detector.scan_candidates().await?;
        self.metrics.increment_users_scanned(total_users_scanned);

        // 2. 候補ごとにプラン構築 → エンキュー
        let snapshots = self.snapshot_repo.list_all().await?;

        for candidate in &candidates {
            self.metrics.increment_candidates_detected();

            // クールダウンチェック
            if self.cooldown_service.is_in_cooldown(&candidate.user).await {
                let remaining = self
                    .cooldown_service
                    .remaining_secs(&candidate.user)
                    .await;

                tracing::info!(
                    target: log_target::CANDIDATE,
                    candidate_id = %candidate.candidate_id,
                    user = %candidate.user,
                    remaining_secs = remaining,
                    "クールダウン中 - スキップ"
                );

                self.metrics.increment_plans_skipped();
                continue;
            }

            // 重複チェック
            if self.deduplicator.has_active_plan(&candidate.user) {
                tracing::debug!(
                    candidate_id = %candidate.candidate_id,
                    user = %candidate.user,
                    "アクティブプランあり - スキップ"
                );
                continue;
            }

            // execute 閾値チェック
            if !self
                .candidate_detector
                .is_execute_candidate(candidate.hf_at_detection)
            {
                tracing::debug!(
                    candidate_id = %candidate.candidate_id,
                    user = %candidate.user,
                    hf = %candidate.hf_at_detection,
                    "HF が実行閾値以上 - 監視のみ"
                );
                continue;
            }

            // プラン構築
            match self.plan_builder.build(candidate, &snapshots).await {
                Ok(plan) => {
                    // 利益チェック
                    if plan.profit_estimate.net_profit_usd < self.config.min_profit_usd {
                        tracing::info!(
                            target: log_target::PROFITABILITY,
                            candidate_id = %candidate.candidate_id,
                            user = %candidate.user,
                            net_profit_usd = %plan.profit_estimate.net_profit_usd,
                            min_profit_usd = %self.config.min_profit_usd,
                            "利益不足 - スキップ"
                        );

                        ExecutionLogFields {
                            candidate_id: candidate.candidate_id,
                            user: candidate.user.clone(),
                            hf_at_detection: candidate.hf_at_detection,
                            hf_at_preflight: None,
                            source_age_secs: candidate.source_age_secs,
                            expected_profit_usd: plan.profit_estimate.net_profit_usd,
                            actual_profit_usd: None,
                            skip_reason: Some(format!(
                                "利益不足: {}USD < {}USD",
                                plan.profit_estimate.net_profit_usd,
                                self.config.min_profit_usd
                            )),
                            abort_reason: None,
                            queue_wait_secs: None,
                        }
                        .log_result();

                        self.metrics.increment_plans_skipped();
                        continue;
                    }

                    self.metrics.increment_plans_created();
                    self.deduplicator
                        .register(candidate.user.clone(), plan.plan_id);

                    if let Err(e) = self.priority_queue.enqueue(plan).await {
                        tracing::warn!(
                            candidate_id = %candidate.candidate_id,
                            error = %e,
                            "キューへの追加失敗"
                        );
                    }
                }
                Err(e) => {
                    tracing::warn!(
                        target: log_target::ERROR,
                        candidate_id = %candidate.candidate_id,
                        user = %candidate.user,
                        error = %e,
                        "プラン構築失敗"
                    );
                }
            }
        }

        // 3. キューから実行
        self.process_queue().await;

        Ok(())
    }

    /// キューのプランを処理
    async fn process_queue(&self) {
        let mut executed = 0;

        while executed < self.config.max_concurrent_executions {
            let Some((plan, wait_secs)) = self.priority_queue.dequeue().await else {
                break;
            };

            let user = plan.user.clone();
            let plan_id = plan.plan_id;

            // ユーザーロック取得
            let _lock = self.user_lock_manager.lock(&user).await;

            // プリフライト再検証
            let hf_preflight = match self
                .revalidation
                .preflight_revalidate(&user, &plan_id)
                .await
            {
                Ok(hf) => hf,
                Err(e) => {
                    tracing::warn!(
                        target: log_target::TX_SUBMISSION,
                        plan_id = %plan_id,
                        user = %user,
                        error = %e,
                        "プリフライト再検証失敗 - スキップ"
                    );

                    self.deduplicator.unregister(&user);
                    self.plan_repo
                        .update_status(&plan_id, PlanStatus::Skipped, None)
                        .await
                        .ok();

                    ExecutionLogFields {
                        candidate_id: plan.candidate_id,
                        user: user.clone(),
                        hf_at_detection: plan.hf_at_detection,
                        hf_at_preflight: None,
                        source_age_secs: 0,
                        expected_profit_usd: plan.profit_estimate.net_profit_usd,
                        actual_profit_usd: None,
                        skip_reason: Some(format!("プリフライト失敗: {}", e)),
                        abort_reason: None,
                        queue_wait_secs: Some(wait_secs),
                    }
                    .log_result();

                    self.metrics.increment_plans_skipped();
                    continue;
                }
            };

            // クォート再検証（最終チェック: 現在価格で収益性・スワップ出力・期限を確認）
            match self.quote_revalidation.revalidate(&plan).await {
                Ok(QuoteRevalidationResult::Valid) => {
                    tracing::debug!(
                        plan_id = %plan_id,
                        user = %user,
                        "クォート再検証通過 → 送信へ進む"
                    );
                }
                Ok(QuoteRevalidationResult::Invalid { reason }) => {
                    tracing::warn!(
                        target: log_target::TX_SUBMISSION,
                        plan_id = %plan_id,
                        user = %user,
                        reason = %reason,
                        "クォート再検証失敗 - 送信中止"
                    );

                    self.deduplicator.unregister(&user);
                    self.plan_repo
                        .update_status(&plan_id, PlanStatus::Skipped, None)
                        .await
                        .ok();

                    ExecutionLogFields {
                        candidate_id: plan.candidate_id,
                        user: user.clone(),
                        hf_at_detection: plan.hf_at_detection,
                        hf_at_preflight: Some(hf_preflight),
                        source_age_secs: 0,
                        expected_profit_usd: plan.profit_estimate.net_profit_usd,
                        actual_profit_usd: None,
                        skip_reason: Some(format!("クォート再検証失敗: {}", reason)),
                        abort_reason: None,
                        queue_wait_secs: Some(wait_secs),
                    }
                    .log_result();

                    self.metrics.increment_plans_skipped();
                    executed += 1;
                    continue;
                }
                Err(e) => {
                    tracing::warn!(
                        target: log_target::ERROR,
                        plan_id = %plan_id,
                        user = %user,
                        error = %e,
                        "クォート再検証中にエラー - 安全のため送信中止"
                    );

                    self.deduplicator.unregister(&user);
                    self.plan_repo
                        .update_status(&plan_id, PlanStatus::Skipped, None)
                        .await
                        .ok();

                    self.metrics.increment_plans_skipped();
                    executed += 1;
                    continue;
                }
            }

            // プランステータス更新
            self.plan_repo
                .update_status(&plan_id, PlanStatus::Submitting, Some(hf_preflight))
                .await
                .ok();

            // 送信（ドライランまたは本送信）
            let attempt_id = Uuid::new_v4();
            let attempt = TxAttempt {
                attempt_id,
                plan_id,
                attempt_number: 1,
                status: PlanStatus::Submitting,
                tx_hash: None,
                skip_reason: None,
                abort_reason: None,
                enqueued_at: Utc::now(),
                submitted_at: Some(Utc::now()),
                completed_at: None,
                queue_wait_secs: Some(wait_secs),
                actual_gas_cost_usd: None,
                actual_profit_usd: None,
            };

            self.attempt_repo.save(&attempt).await.ok();

            match self.sender.send(&plan).await {
                Ok(result) => {
                    let final_status = if result.success {
                        PlanStatus::Success
                    } else {
                        PlanStatus::Failed
                    };

                    tracing::info!(
                        target: log_target::EXECUTION_RESULT,
                        plan_id = %plan_id,
                        candidate_id = %plan.candidate_id,
                        user = %user,
                        tx_hash = %result.tx_hash,
                        success = result.success,
                        hf_at_detection = %plan.hf_at_detection,
                        hf_at_preflight = %hf_preflight,
                        net_profit_usd = %plan.profit_estimate.net_profit_usd,
                        queue_wait_secs = wait_secs,
                        dry_run = self.config.dry_run,
                        "実行完了"
                    );

                    if result.success {
                        self.metrics.increment_executions_success();
                    } else {
                        self.metrics.increment_executions_failed();
                    }

                    self.plan_repo
                        .update_status(&plan_id, final_status, None)
                        .await
                        .ok();

                    // クールダウン設定
                    self.cooldown_service
                        .set_execution_cooldown(&user, "実行後クールダウン")
                        .await
                        .ok();
                }
                Err(e) => {
                    tracing::error!(
                        target: log_target::ERROR,
                        plan_id = %plan_id,
                        user = %user,
                        error = %e,
                        "送信エラー"
                    );

                    self.metrics.increment_executions_failed();
                    self.plan_repo
                        .update_status(&plan_id, PlanStatus::Failed, None)
                        .await
                        .ok();

                    self.cooldown_service
                        .set_failure_cooldown(&user, &e.to_string())
                        .await
                        .ok();
                }
            }

            self.deduplicator.unregister(&user);
            executed += 1;
        }
    }
}
