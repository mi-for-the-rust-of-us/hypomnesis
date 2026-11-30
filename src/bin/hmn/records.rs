// SPDX-License-Identifier: MIT OR Apache-2.0

//! The records `hmn watch --json` writes, as documented Rust types.
//!
//! Compiled only with the `schema` feature (default-off). The types describe
//! the records; they are not wired to the hand-written writers in
//! [`crate::watch`] and [`crate::spill`], which stay the source of the bytes
//! on the wire until the maintainer agrees to move them. What the types
//! give today is `docs/schema/hmn-watch.schema.json`, a JSON Schema (draft
//! 2020-12) generated from them with `schemars`, and a test that fails when
//! the committed file no longer matches (`watch_schema_matches_the_committed_file`).
//!
//! Every key a writer always emits is `required`. A key that is always
//! present but may be `null` is required and nullable. No type forbids
//! unknown keys: a consumer that reads this schema strictly is stricter
//! than the stream.
//!
//! Doc comments are the schema's `description`s, so they avoid intra-doc
//! links, which a JSON file cannot resolve.

use std::borrow::Cow;
use std::marker::PhantomData;

use schemars::{JsonSchema, Schema, SchemaGenerator};

/// Schema stand-in for an `Option<T>` field the writer always emits.
///
/// `schemars` drops an `Option` field from `required`, which would let a
/// record omit a key the writers never omit, and `#[schemars(required)]`
/// drops the `null` alternative instead. This type gives the schema of
/// `Option<T>` (the value or `null`) without being an `Option`, so the field
/// is both required and nullable.
struct Nullable<T>(PhantomData<T>);

impl<T: JsonSchema> JsonSchema for Nullable<T> {
    fn inline_schema() -> bool {
        true
    }

    fn schema_name() -> Cow<'static, str> {
        Option::<T>::schema_name()
    }

    fn json_schema(generator: &mut SchemaGenerator) -> Schema {
        Option::<T>::json_schema(generator)
    }
}

/// One line of `hmn watch --json` output, discriminated by its `kind` key.
///
/// The stream is one `start` record, then `sample` records (one per watched
/// process per interval), then one `summary` record. A `start` with no
/// closing `summary` means the run was cut short.
#[derive(Debug, Clone, JsonSchema)]
#[schemars(tag = "kind", rename_all = "snake_case")]
pub enum WatchRecord {
    /// The first record, written once at attach.
    Start(WatchStart),
    /// One watched process's reading for one interval.
    Sample(WatchSample),
    /// The closing record, written once when the watch ends.
    Summary(WatchSummary),
}

/// The `start` record: which `hmn` build ran, the invocation, the device,
/// the timing, and how processes were chosen. Makes a capture
/// self-describing.
#[derive(Debug, Clone, JsonSchema)]
pub struct WatchStart {
    /// Milliseconds since attach. Always `0` on this record.
    pub t_ms: u64,
    /// UTC wall-clock time of the first sample, ISO-8601 with millisecond
    /// precision (`YYYY-MM-DDThh:mm:ss.mmmZ`).
    pub wall_clock: String,
    /// The `hmn` version that wrote the stream (`CARGO_PKG_VERSION`).
    pub hmn_version: String,
    /// The invocation, every argument as typed, except that the program path
    /// is reduced to its file name.
    pub argv: Vec<String>,
    /// Zero-based index of the watched GPU.
    pub device: u32,
    /// Model name of the watched GPU. `null` when the backend has no name.
    #[schemars(with = "Nullable<String>")]
    pub device_name: Option<String>,
    /// The sampling interval in milliseconds.
    pub interval_ms: u64,
    /// The requested watch duration in milliseconds. `null` when the watch
    /// runs until interrupted.
    #[schemars(with = "Nullable<u64>")]
    pub duration_ms: Option<u64>,
    /// How processes were chosen.
    pub selection: WatchSelection,
}

/// How `hmn watch` chooses the processes it follows: the machine-readable
/// counterpart of the mode and criterion on the stderr header.
#[derive(Debug, Clone, JsonSchema)]
pub struct WatchSelection {
    /// `explicit` when process IDs were given on the command line, `top`
    /// for auto-selection once at attach, `follow_new` for auto-selection
    /// repeated every interval (`--follow-new`).
    pub mode: WatchSelectionMode,
    /// The explicit process IDs, in the order given. Empty in the two
    /// auto-selecting modes.
    pub pids: Vec<u32>,
    /// How many processes auto-selection keeps (`--top`). `null` in
    /// `explicit` mode, where it is ignored.
    #[schemars(with = "Nullable<u64>")]
    pub top: Option<u64>,
    /// The `--filter` patterns as typed. Empty means no name filter; a name
    /// qualifies when it contains any one of them, ignoring case.
    pub filters: Vec<String>,
    /// `--min`: the smallest total footprint, in bytes, a process needs to be
    /// considered. `null` when `--min` was not given.
    #[schemars(with = "Nullable<u64>")]
    pub min_bytes: Option<u64>,
}

/// The values of [`WatchSelection::mode`].
#[derive(Debug, Clone, Copy, JsonSchema)]
#[schemars(rename_all = "snake_case")]
pub enum WatchSelectionMode {
    /// Exactly the process IDs given on the command line are watched.
    Explicit,
    /// The top processes by committed VRAM are chosen once at attach.
    Top,
    /// The top processes are re-chosen every interval (`--follow-new`).
    FollowNew,
}

/// A `sample` record: one watched process's reading for one interval. All
/// rows of one interval share `t_ms` and `wall_clock`.
#[derive(Debug, Clone, JsonSchema)]
pub struct WatchSample {
    /// Milliseconds since attach, taken just before the interval's
    /// listing call.
    pub t_ms: u64,
    /// UTC wall-clock time captured at the same instant as `t_ms`,
    /// ISO-8601 with millisecond precision.
    pub wall_clock: String,
    /// The process ID.
    pub pid: u32,
    /// The process name. `null` when neither the listing nor a direct lookup
    /// could name the process.
    #[schemars(with = "Nullable<String>")]
    pub name: Option<String>,
    /// Committed VRAM bytes of this process on the watched GPU this
    /// interval.
    pub used_bytes: u64,
    /// Signed change of `used_bytes` against the previous interval, in bytes;
    /// negative when memory was freed.
    pub used_delta_bytes: i64,
    /// Shared-resident bytes of this process this interval: the GPU memory
    /// Windows moved out to system RAM (Task Manager's *Shared GPU memory*).
    pub shared_used_bytes: u64,
    /// Signed change of `shared_used_bytes` against the previous interval, in
    /// bytes.
    pub shared_delta_bytes: i64,
    /// Whether the watched GPU is spilling at this interval. The same value
    /// on every row of one interval. `null` when spill is not measurable
    /// here, never collapsed into `false`.
    #[schemars(with = "Nullable<bool>")]
    pub spilling: Option<bool>,
    /// Whether this process is being paged this interval: the GPU is
    /// spilling and its shared bytes are at least 256 MiB. `null` exactly
    /// when `spilling` is.
    #[schemars(with = "Nullable<bool>")]
    pub paged: Option<bool>,
}

/// The `summary` record, written once when the watch ends: the spill report
/// of the watched GPU, then the per-process peaks. The `measurable: false`
/// all-zeros shape is written when spill tracking is unavailable, so a
/// consumer parses one shape either way.
#[derive(Debug, Clone, JsonSchema)]
pub struct WatchSummary {
    /// Whether the spill tracker had a live measurement source. `false`
    /// distinguishes "no spill because none occurred" from "no spill because
    /// this platform cannot tell".
    pub measurable: bool,
    /// Whether any spill episode was observed.
    pub spilled: bool,
    /// Number of successful spill observations folded into the report. `0`
    /// where spill is not measurable.
    pub observations: u64,
    /// The first observation's shared-resident reading, in bytes: the
    /// baseline the growth threshold is measured against. `0` when nothing
    /// was observed.
    pub baseline_shared_bytes: u64,
    /// Highest shared-resident reading across the watch, in bytes. `0` when
    /// nothing was observed.
    pub peak_shared_bytes: u64,
    /// Highest dedicated-resident reading across the watch, in bytes. `0`
    /// when nothing was observed.
    pub peak_dedicated_bytes: u64,
    /// The adapter's dedicated VRAM capacity in bytes. `0` means unknown, not
    /// a real capacity.
    pub dedicated_limit_bytes: u64,
    /// Total duration of all spill episodes, in milliseconds.
    pub total_spill_duration_ms: u64,
    /// Every spill episode, in observation order. Empty when no spill was
    /// observed.
    pub episodes: Vec<WatchSpillEpisode>,
    /// `hmn ps`'s one-snapshot verdict taken at attach. `true` means the
    /// baseline already includes a spill under way, which the episodes do not
    /// count. `null` when not measurable.
    #[schemars(with = "Nullable<bool>")]
    pub spilling_at_attach: Option<bool>,
    /// One entry per watched process: its peaks and baselines.
    pub per_pid: Vec<WatchPidSummary>,
}

/// One spill episode in a `summary` record: a stretch of consecutive
/// observations in which shared-resident bytes grew past the threshold.
#[derive(Debug, Clone, JsonSchema)]
pub struct WatchSpillEpisode {
    /// Label of the observation that started the episode.
    pub start_label: String,
    /// Label of the observation that ended it. `null` for an episode still
    /// open when the watch ended.
    #[schemars(with = "Nullable<String>")]
    pub end_label: Option<String>,
    /// Highest shared-resident reading during the episode, in bytes.
    pub peak_shared_bytes: u64,
    /// Number of observations in the episode.
    pub observations: u64,
    /// Duration of the episode in milliseconds.
    pub duration_ms: u64,
}

/// End-of-watch peaks and baselines of one watched process.
#[derive(Debug, Clone, JsonSchema)]
pub struct WatchPidSummary {
    /// The process ID.
    pub pid: u32,
    /// The name from the most recent sample that resolved one, else the latest
    /// direct lookup's. `null` when none resolved.
    #[schemars(with = "Nullable<String>")]
    pub name: Option<String>,
    /// Committed bytes at the first sample.
    pub baseline_used_bytes: u64,
    /// Highest committed reading across the watch, in bytes.
    pub peak_used_bytes: u64,
    /// Shared-resident bytes at the first sample.
    pub baseline_shared_bytes: u64,
    /// Highest shared-resident reading across the watch, in bytes.
    pub peak_shared_bytes: u64,
    /// Whether this process was paged in at least one interval. `null` when
    /// spill was not measurable for this run.
    #[schemars(with = "Nullable<bool>")]
    pub paged: Option<bool>,
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    /// Path of the committed schema, relative to the crate root.
    const SCHEMA_PATH: &str = "docs/schema/hmn-watch.schema.json";

    /// Environment variable that makes the drift test rewrite the committed
    /// schema instead of comparing with it.
    const WRITE_ENV: &str = "HMN_WRITE_SCHEMA";

    #[test]
    fn watch_schema_matches_the_committed_file() {
        let schema = schemars::schema_for!(WatchRecord);
        let mut generated = serde_json::to_string_pretty(&schema).unwrap();
        generated.push('\n');
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(SCHEMA_PATH);
        if std::env::var_os(WRITE_ENV).is_some() {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, &generated).unwrap();
            return;
        }
        let committed = std::fs::read_to_string(&path).unwrap_or_default();
        assert!(
            committed == generated,
            "{SCHEMA_PATH} is out of date; regenerate it with \
             `{WRITE_ENV}=1 cargo test --features schema --bin hmn watch_schema`"
        );
    }
}
