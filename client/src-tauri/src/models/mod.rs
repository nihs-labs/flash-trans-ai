//! Model store: catalog, downloads, install/delete, active model (SPEC-006).

pub mod catalog;
pub mod dev_hosts;
pub mod download;
pub mod error;
pub mod explainer;
pub mod hardware;
pub mod remote;
pub mod state;
pub mod store;
pub mod system;

pub use catalog::{
    BUILTIN_CATALOG, Catalog, HardwarePolicy, ModelKind, ModelStatus, NetPolicy, Tier,
};
pub use dev_hosts::dev_catalog_hosts;
pub use download::RetryPolicy;
pub use error::{ModelError, ModelResult};
pub use hardware::{BlockReason, HwSnapshot, Machine, SlowReason};
pub use remote::{CatalogFetcher, FetcherConfig, SyncOutcome};
pub use state::ModelState;
pub use store::{
    ActiveModels, CatalogSync, EventSink, Fit, Listing, ModelStore, ModelView, ProgressEvent,
    StoreConfig,
};
pub use system::{RealSystem, SystemInfo};
