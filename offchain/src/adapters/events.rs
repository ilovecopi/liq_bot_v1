/// イベントアダプタープレースホルダー
/// Aptos イベントストリームの将来拡張用

use anyhow::Result;
use async_trait::async_trait;
use serde::{Deserialize, Serialize};

use crate::domain::AptosAddress;

/// Aptos オンチェーンイベント
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChainEvent {
    pub sequence_number: u64,
    pub event_type: String,
    pub data: serde_json::Value,
    pub transaction_version: u64,
}

/// イベントポートトレイト（将来のイベント駆動アーキテクチャ用）
#[async_trait]
pub trait EventsPort: Send + Sync {
    /// アカウントのイベントを取得
    async fn get_account_events(
        &self,
        address: &AptosAddress,
        event_handle_field: &str,
        limit: u64,
    ) -> Result<Vec<ChainEvent>>;

    /// 特定バージョン以降のイベントをストリーム取得
    async fn get_events_since(
        &self,
        event_type: &str,
        start_version: u64,
    ) -> Result<Vec<ChainEvent>>;
}

/// イベントアダプター（プレースホルダー実装）
/// NOTE: MVP では使用しない。将来のイベント駆動に備えたスタブ
pub struct EventsAdapter;

#[async_trait]
impl EventsPort for EventsAdapter {
    async fn get_account_events(
        &self,
        _address: &AptosAddress,
        _event_handle_field: &str,
        _limit: u64,
    ) -> Result<Vec<ChainEvent>> {
        // TODO: Aptos Events API の実装
        tracing::warn!("EventsAdapter は未実装（プレースホルダー）");
        Ok(vec![])
    }

    async fn get_events_since(
        &self,
        _event_type: &str,
        _start_version: u64,
    ) -> Result<Vec<ChainEvent>> {
        // TODO: イベントストリーミングの実装
        tracing::warn!("EventsAdapter.get_events_since は未実装");
        Ok(vec![])
    }
}

/// モック実装（テスト用）
pub struct MockEventsAdapter {
    pub events: Vec<ChainEvent>,
}

impl MockEventsAdapter {
    pub fn new() -> Self {
        Self { events: vec![] }
    }

    pub fn with_events(events: Vec<ChainEvent>) -> Self {
        Self { events }
    }
}

#[async_trait]
impl EventsPort for MockEventsAdapter {
    async fn get_account_events(
        &self,
        _address: &AptosAddress,
        _event_handle_field: &str,
        limit: u64,
    ) -> Result<Vec<ChainEvent>> {
        let n = (limit as usize).min(self.events.len());
        Ok(self.events[..n].to_vec())
    }

    async fn get_events_since(
        &self,
        _event_type: &str,
        start_version: u64,
    ) -> Result<Vec<ChainEvent>> {
        Ok(self
            .events
            .iter()
            .filter(|e| e.transaction_version >= start_version)
            .cloned()
            .collect())
    }
}
