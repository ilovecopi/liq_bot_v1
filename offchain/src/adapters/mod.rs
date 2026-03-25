/// アダプターモジュール
/// 外部システムとのインターフェース境界

pub mod aave_view;
pub mod events;
pub mod fullnode;
pub mod indexer;
pub mod oracle;

pub use aave_view::AaveViewAdapter;
pub use events::EventsAdapter;
pub use fullnode::FullnodeAdapter;
pub use indexer::IndexerAdapter;
pub use oracle::OracleAdapter;
