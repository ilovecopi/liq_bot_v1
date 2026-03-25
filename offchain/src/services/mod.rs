/// サービスモジュール
/// ドメインロジックとアダプターを組み合わせたユースケース実装

pub mod candidate_detector;
pub mod cooldown;
pub mod quote_revalidation;
pub mod revalidation;
pub mod snapshot_builder;

pub use candidate_detector::{CandidateDetector, ScanResult};
pub use cooldown::CooldownService;
pub use quote_revalidation::{QuoteRevalidationResult, QuoteRevalidationService};
pub use revalidation::RevalidationService;
pub use snapshot_builder::SnapshotBuilder;
