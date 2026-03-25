/// ユーザーロックマネージャー
/// 同一ユーザーへの並行実行を防ぐ

use dashmap::DashMap;
use std::sync::Arc;
use tokio::sync::{Mutex, OwnedMutexGuard};

use crate::domain::AptosAddress;

/// ユーザーロックマネージャー
pub struct UserLockManager {
    locks: DashMap<AptosAddress, Arc<Mutex<()>>>,
}

impl UserLockManager {
    pub fn new() -> Self {
        Self {
            locks: DashMap::new(),
        }
    }

    /// ユーザーロックを取得（非同期、待機あり）
    pub async fn lock(&self, user: &AptosAddress) -> OwnedMutexGuard<()> {
        let mutex = self
            .locks
            .entry(user.clone())
            .or_insert_with(|| Arc::new(Mutex::new(())))
            .clone();

        tracing::debug!(user = %user, "ユーザーロック取得中");
        let guard = mutex.lock_owned().await;
        tracing::debug!(user = %user, "ユーザーロック取得完了");
        guard
    }

    /// ロック中のユーザー数
    pub fn locked_count(&self) -> usize {
        self.locks
            .iter()
            .filter(|entry| entry.try_lock().is_err())
            .count()
    }
}

impl Default for UserLockManager {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    #[tokio::test]
    async fn 同一ユーザーの並行実行が防がれる() {
        let manager = Arc::new(UserLockManager::new());
        let counter = Arc::new(AtomicUsize::new(0));
        let concurrent_max = Arc::new(AtomicUsize::new(0));

        let mut handles = vec![];
        for _ in 0..5 {
            let m = manager.clone();
            let c = counter.clone();
            let cm = concurrent_max.clone();
            handles.push(tokio::spawn(async move {
                let _guard = m.lock(&"0xtest".to_string()).await;
                let current = c.fetch_add(1, Ordering::SeqCst) + 1;
                cm.fetch_max(current, Ordering::SeqCst);
                tokio::time::sleep(tokio::time::Duration::from_millis(10)).await;
                c.fetch_sub(1, Ordering::SeqCst);
            }));
        }

        for h in handles {
            h.await.unwrap();
        }

        // 最大並行数は 1 であるべき
        assert_eq!(concurrent_max.load(Ordering::SeqCst), 1);
    }
}
