/// クールダウンリポジトリ インメモリ実装

use anyhow::Result;
use async_trait::async_trait;
use dashmap::DashMap;

use crate::domain::AptosAddress;
use crate::services::cooldown::CooldownState;
use crate::storage::CooldownRepository;

/// インメモリクールダウンリポジトリ
pub struct InMemoryCooldownRepository {
    store: DashMap<AptosAddress, CooldownState>,
}

impl InMemoryCooldownRepository {
    pub fn new() -> Self {
        Self {
            store: DashMap::new(),
        }
    }
}

impl Default for InMemoryCooldownRepository {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl CooldownRepository for InMemoryCooldownRepository {
    async fn save_cooldown(&self, state: &CooldownState) -> Result<()> {
        self.store.insert(state.user.clone(), state.clone());
        Ok(())
    }

    async fn get_cooldown(&self, user: &AptosAddress) -> Result<Option<CooldownState>> {
        Ok(self.store.get(user).map(|s| s.clone()))
    }

    async fn remove_cooldown(&self, user: &AptosAddress) -> Result<()> {
        self.store.remove(user);
        Ok(())
    }

    async fn list_active(&self) -> Result<Vec<CooldownState>> {
        Ok(self
            .store
            .iter()
            .filter(|entry| entry.is_active())
            .map(|entry| entry.clone())
            .collect())
    }
}
