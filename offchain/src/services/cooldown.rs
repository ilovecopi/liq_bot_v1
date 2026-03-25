/// クールダウンサービス
/// ユーザーごとのクールダウン管理

use anyhow::Result;
use chrono::{DateTime, Utc};
use dashmap::DashMap;
use std::sync::Arc;
use uuid::Uuid;

use crate::domain::AptosAddress;
use crate::storage::CooldownRepository;

/// クールダウン状態
#[derive(Debug, Clone)]
pub struct CooldownState {
    pub user: AptosAddress,
    /// クールダウン終了時刻
    pub expires_at: DateTime<Utc>,
    /// 理由
    pub reason: String,
}

impl CooldownState {
    /// クールダウン中か
    pub fn is_active(&self) -> bool {
        Utc::now() < self.expires_at
    }

    /// 残り秒数
    pub fn remaining_secs(&self) -> u64 {
        let remaining = (self.expires_at - Utc::now()).num_seconds();
        remaining.max(0) as u64
    }
}

/// クールダウンサービス
pub struct CooldownService {
    /// インメモリキャッシュ（高速チェック用）
    cache: DashMap<AptosAddress, CooldownState>,
    /// 永続化リポジトリ
    repo: Arc<dyn CooldownRepository>,
    /// ユーザーごとのクールダウン秒数
    per_user_cooldown_secs: u64,
    /// 失敗後のクールダウン秒数
    failure_cooldown_secs: u64,
}

impl CooldownService {
    pub fn new(
        repo: Arc<dyn CooldownRepository>,
        per_user_cooldown_secs: u64,
        failure_cooldown_secs: u64,
    ) -> Self {
        Self {
            cache: DashMap::new(),
            repo,
            per_user_cooldown_secs,
            failure_cooldown_secs,
        }
    }

    /// クールダウン中か確認
    pub async fn is_in_cooldown(&self, user: &AptosAddress) -> bool {
        // インメモリキャッシュを先に確認
        if let Some(state) = self.cache.get(user) {
            if state.is_active() {
                return true;
            }
        }

        // リポジトリを確認
        match self.repo.get_cooldown(user).await {
            Ok(Some(state)) if state.is_active() => {
                // キャッシュを更新
                self.cache.insert(user.clone(), state);
                true
            }
            _ => false,
        }
    }

    /// 残りクールダウン秒数
    pub async fn remaining_secs(&self, user: &AptosAddress) -> u64 {
        if let Some(state) = self.cache.get(user) {
            if state.is_active() {
                return state.remaining_secs();
            }
        }
        0
    }

    /// 実行後クールダウンを設定
    pub async fn set_execution_cooldown(
        &self,
        user: &AptosAddress,
        reason: &str,
    ) -> Result<()> {
        let expires_at =
            Utc::now() + chrono::Duration::seconds(self.per_user_cooldown_secs as i64);

        let state = CooldownState {
            user: user.clone(),
            expires_at,
            reason: reason.to_string(),
        };

        self.cache.insert(user.clone(), state.clone());

        if let Err(e) = self.repo.save_cooldown(&state).await {
            tracing::warn!(
                user = %user,
                error = %e,
                "クールダウン永続化失敗"
            );
        }

        tracing::info!(
            user = %user,
            expires_at = %expires_at,
            cooldown_secs = self.per_user_cooldown_secs,
            "実行クールダウン設定"
        );

        Ok(())
    }

    /// 失敗後クールダウンを設定
    pub async fn set_failure_cooldown(
        &self,
        user: &AptosAddress,
        reason: &str,
    ) -> Result<()> {
        let expires_at =
            Utc::now() + chrono::Duration::seconds(self.failure_cooldown_secs as i64);

        let state = CooldownState {
            user: user.clone(),
            expires_at,
            reason: format!("失敗: {}", reason),
        };

        self.cache.insert(user.clone(), state.clone());

        if let Err(e) = self.repo.save_cooldown(&state).await {
            tracing::warn!(
                user = %user,
                error = %e,
                "失敗クールダウン永続化失敗"
            );
        }

        tracing::warn!(
            user = %user,
            expires_at = %expires_at,
            failure_cooldown_secs = self.failure_cooldown_secs,
            reason = %reason,
            "失敗クールダウン設定"
        );

        Ok(())
    }

    /// クールダウンを解除
    pub async fn clear_cooldown(&self, user: &AptosAddress) -> Result<()> {
        self.cache.remove(user);
        self.repo.remove_cooldown(user).await?;
        tracing::debug!(user = %user, "クールダウン解除");
        Ok(())
    }
}
