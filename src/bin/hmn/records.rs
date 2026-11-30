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
//! The types describe v0.2.16's records plus the multi-GPU proposal: a
//! `device` on every sample, a `gap` record for intervals in which a GPU
//! could not be listed, per-GPU and per-(process, GPU) entries in the
//! summary, and a `scope` object saying what the run did not see. A field
//! the proposal replaces stays, marked `#[deprecated]` (so the schema
//! carries `"deprecated": true`), with a defined value for the grace period
//! the maintainer sets. Names follow one rule: an array is named by the
//! plural of its entries' key (`devices[]` of `device`, `pids[]` of `pid`).
//!
//! The types describe the streams written by the release that adds those
//! keys; a stream written by `hmn` 0.2.16 or earlier lacks them and
//! validates against the v0.2.16 schema (the first commit of this change),
//! not against this one.
//!
//! Every key a writer always emits is `required`. A key that is always
//! present but may be `null` is required and nullable. No type forbids
//! unknown keys: a consumer that reads this schema strictly is stricter
//! than the stream.
//!
//! One name can denote different subjects in different records, defined by
//! the path: `gap.failed_devices` is the GPUs that failed in one interval,
//! `scope.failed_devices` the GPUs that failed in the run, with counters;
//! `scope.beyond_top.devices` is the GPUs of the processes `--top` left out,
//! `summary.devices` the GPUs the watched processes used;
//! `selection.pids` the process IDs requested, `summary.pids` the (process,
//! GPU) pairs watched; `peak_used_bytes` the peak of its entry's own subject
//! (a process summed over its GPUs in `per_pid`, a process on one GPU in
//! `pids`, all watched processes on one GPU in `devices`).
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
/// The stream is one `start` record, then, per interval, an optional `gap`
/// record and the `sample` records (one per watched process per GPU it
/// holds memory on), then one `summary` record. A `start` with no closing
/// `summary` means the run was cut short. A reader ignores a record whose
/// `kind` it does not know, as it ignores a key it does not know.
#[derive(Debug, Clone, JsonSchema)]
#[schemars(tag = "kind", rename_all = "snake_case")]
pub enum WatchRecord {
    /// The first record, written once at attach.
    Start(WatchStart),
    /// One watched process's reading on one GPU for one interval.
    Sample(WatchSample),
    /// An interval in which at least one GPU could not be listed.
    Gap(WatchGap),
    /// The closing record, written once when the watch ends.
    Summary(WatchSummary),
}

/// The `start` record: which `hmn` build ran, the invocation, the GPUs,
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
    /// Zero-based index of the first GPU that answered at attach. Its value
    /// during the grace period. Not the watched GPU when
    /// `sampled_device_count` is above `1`: the GPU of each reading is
    /// `sample.device`.
    #[deprecated(note = "use `sample.device` and `summary.devices`")]
    pub device: u32,
    /// Model name of the first GPU that answered at attach. `null` when the
    /// backend has no name. Its value during the grace period, with the same
    /// caveat as `device`; the name of each used GPU is
    /// `summary.devices[].device_name`.
    #[deprecated(note = "use `summary.devices`")]
    #[schemars(with = "Nullable<String>")]
    pub device_name: Option<String>,
    /// How many GPUs are attempted every interval, attach-failed ones
    /// included because they are retried. `1` under `--device`. A count, not
    /// a list: it names no idle GPU. Absent from `hmn_version` 0.2.16 and
    /// earlier.
    pub sampled_device_count: u32,
    /// The sampling interval in milliseconds.
    pub interval_ms: u64,
    /// The requested watch duration in milliseconds. `null` when the watch
    /// runs until interrupted.
    #[schemars(with = "Nullable<u64>")]
    pub duration_ms: Option<u64>,
    /// How processes were chosen.
    pub selection: WatchSelection,
    /// What the run could not see, as known at attach: failed GPUs, refused
    /// processes, processes left out by `--top`. Absent from `hmn_version`
    /// 0.2.16 and earlier.
    pub scope: WatchScope,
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
    /// auto-selecting modes. The processes requested, not the processes
    /// watched: those are `summary.pids[].pid`.
    pub pids: Vec<u32>,
    /// The GPUs the user named with `--device`, in the order given. `null`
    /// when none was named, which means every GPU. The set the user chose,
    /// not the set that answered: a named GPU that failed is in
    /// `scope.failed_devices`. Absent from `hmn_version` 0.2.16 and earlier,
    /// where `--device` took one index and defaulted to `0`.
    #[schemars(with = "Nullable<Vec<u32>>")]
    pub devices: Option<Vec<u32>>,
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

/// The values of `selection.mode`.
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

/// What a run could not see, in the `start` record (as known at attach) and
/// again in the `summary` record (over the whole run, except where a key
/// says otherwise).
#[derive(Debug, Clone, JsonSchema)]
pub struct WatchScope {
    /// One entry per GPU that failed to list, over the run so far (in
    /// `summary`, over the whole run), with counters; `gap.failed_devices`
    /// is the GPUs of one interval. Empty when none failed. A GPU that
    /// answered again stays listed, and no key says whether it recovered.
    pub failed_devices: Vec<WatchFailedDevice>,
    /// Processes the OS refused to read, counted host-wide once at attach:
    /// the same value in `start` and in `summary`. A process refused later is
    /// neither followed nor counted. `0` where nothing is refused (off
    /// macOS).
    pub denied_pid_count: u32,
    /// The processes `--top` left out and the GPUs they sit on: in `start`,
    /// at attach; in `summary`, as of the last interval.
    pub beyond_top: WatchBeyondTop,
    /// `true` under `--follow-new`, where processes that appear later are
    /// followed. `false` states the rule, not what happened: it says nothing
    /// about whether any process appeared.
    pub new_pids_followed: bool,
}

/// A GPU that failed to list, in `scope.failed_devices[]`.
#[derive(Debug, Clone, JsonSchema)]
pub struct WatchFailedDevice {
    /// Zero-based index of the GPU.
    pub device: u32,
    /// The failure text of its latest failed listing, the one at
    /// `last_failed_t_ms`. Free-form and backend-specific, not an enumeration;
    /// the text of each failed interval is in that interval's `gap` record.
    pub error: String,
    /// Milliseconds since attach of its first failed listing. `0` when it
    /// failed at attach.
    pub first_failed_t_ms: u64,
    /// Milliseconds since attach of its latest failed listing.
    pub last_failed_t_ms: u64,
    /// How many intervals its listing failed in.
    pub failed_interval_count: u32,
}

/// Processes left out by `--top N`, in `scope.beyond_top`.
#[derive(Debug, Clone, JsonSchema)]
pub struct WatchBeyondTop {
    /// How many processes were left out: at attach for `top` and for
    /// `explicit`; under `--follow-new`, the count of the latest interval,
    /// not a total over the run. `0` when `--top` left none out.
    pub pid_count: u32,
    /// The GPUs those processes sit on (not the used GPUs of `summary.devices`),
    /// in index order. Empty when `pid_count` is `0`.
    pub devices: Vec<WatchDeviceRef>,
}

/// A GPU named by its index, in `scope.beyond_top.devices[]`.
#[derive(Debug, Clone, JsonSchema)]
pub struct WatchDeviceRef {
    /// Zero-based index of the GPU.
    pub device: u32,
}

/// A `sample` record: one watched process's reading on one GPU for one
/// interval. All rows of one interval share `t_ms` and `wall_clock`. A
/// process on several GPUs has one row per GPU, so key a reader's rows by
/// `(pid, device)`, never by `(t_ms, pid)`. In `hmn_version` 0.2.16 and
/// earlier a process not on the one watched GPU read as a row of zeros, not
/// as data.
///
/// Row rules. A newly watched process starts with a row whose delta is `0`
/// (its baseline is its first reading). The first row of a (process, GPU)
/// pair for a process already watched has `used_delta_bytes` equal to its
/// `used_bytes` when that GPU answered the interval before (the pair read
/// `0` there); when that GPU did not answer, nothing was read, so the delta
/// is `0` and the baseline is the first reading, as for a new process. After
/// a `null` row, a pair's delta is taken against its last reading from an
/// interval in which its GPU answered. A pair whose bytes drop to `0` gets
/// one row at `0` with the negative delta, then no more rows, and stays in
/// `summary.pids`. A pair never seen on a GPU that fails gets no row: it is
/// unknown, not `0`.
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
    /// Zero-based index of the GPU the row's bytes are on. `null` when the
    /// process is not listed on any GPU that answered this interval; the
    /// bytes are then `0`, as in `hmn_version` 0.2.16 and earlier, which could
    /// not tell an exited process from one holding nothing. Absent from
    /// 0.2.16 and earlier.
    #[schemars(with = "Nullable<u32>")]
    pub device: Option<u32>,
    /// Committed VRAM bytes of this process on this GPU this interval. `null`
    /// when that GPU's listing failed this interval.
    #[schemars(with = "Nullable<u64>")]
    pub used_bytes: Option<u64>,
    /// Signed change of `used_bytes` against the last good sample of this
    /// process on this GPU, in bytes; negative when memory was freed. `null`
    /// when that GPU's listing failed this interval.
    #[schemars(with = "Nullable<i64>")]
    pub used_delta_bytes: Option<i64>,
    /// Bytes of this process on this GPU that Windows moved out to system
    /// RAM (Task Manager's *Shared GPU memory*); not memory shared between
    /// GPUs. `0` on every backend but Windows `PDH`, which is the only one
    /// with such a counter: `spilling: null` marks that case (and also a
    /// Windows spill tracker that failed, where the bytes are real), and the
    /// key keeps `0`, never `null`, there. `null` only when that GPU's listing
    /// failed this interval.
    #[schemars(with = "Nullable<u64>")]
    pub shared_used_bytes: Option<u64>,
    /// Signed change of `shared_used_bytes` against the last good sample, in
    /// bytes. `0` wherever `shared_used_bytes` is a constant `0`. `null` when
    /// that GPU's listing failed this interval.
    #[schemars(with = "Nullable<i64>")]
    pub shared_delta_bytes: Option<i64>,
    /// Whether this GPU is spilling at this interval. The same value on every
    /// row of this GPU in one interval. `null` when spill is not measurable
    /// here (never collapsed into `false`): off Windows, where spill cannot
    /// exist, or on Windows when the tracker could not be built; also `null`
    /// when the GPU's listing failed. On Windows with a failed tracker the
    /// shared bytes are still real readings.
    #[schemars(with = "Nullable<bool>")]
    pub spilling: Option<bool>,
    /// Whether this process is being paged on this GPU this interval: the GPU
    /// is spilling and its shared bytes are at least 256 MiB. `null` exactly
    /// when `spilling` is.
    #[schemars(with = "Nullable<bool>")]
    pub paged: Option<bool>,
}

/// A `gap` record: written for each interval after attach in which a sampled
/// GPU's listing failed, before that interval's `sample` records. The JSON
/// mirror of the stderr failure line. Failures at attach are not repeated
/// here: they are in `start.scope.failed_devices`, so there is no `gap` at
/// `t_ms` `0`.
#[derive(Debug, Clone, JsonSchema)]
pub struct WatchGap {
    /// Milliseconds since attach of the interval.
    pub t_ms: u64,
    /// UTC wall-clock time of the interval, ISO-8601 with millisecond
    /// precision.
    pub wall_clock: String,
    /// Every GPU whose listing failed this interval (the whole run's failed
    /// GPUs are `scope.failed_devices`). Never empty.
    pub failed_devices: Vec<WatchGapDevice>,
}

/// A GPU that failed to list in one interval, in `gap.failed_devices[]`.
#[derive(Debug, Clone, JsonSchema)]
pub struct WatchGapDevice {
    /// Zero-based index of the GPU.
    pub device: u32,
    /// The failure text for this interval.
    pub error: String,
}

/// The `summary` record, written once when the watch ends: the spill report
/// per used GPU, the per-(process, GPU) peaks, and the run's scope.
///
/// The nine spill keys and `spilling_at_attach` at the top level are
/// deprecated aggregates over `devices`, each defined in its own comment.
/// When no used GPU is measurable (including when `devices` is empty), every
/// one of them carries the value `hmn` 0.2.16 writes for an unmeasurable
/// device: `measurable: false`, `false`, `0`, `[]`, and `spilling_at_attach:
/// null`, so a consumer parses one shape either way. Under `--device N` on a
/// GPU no watched process uses, `devices` is empty, so the top-level spill
/// keys do not carry the GPU-wide spill signal `hmn` 0.2.16 wrote for that
/// GPU.
#[derive(Debug, Clone, JsonSchema)]
pub struct WatchSummary {
    /// Whether the spill tracker had a live measurement source. `false`
    /// distinguishes "no spill because none occurred" from "no spill because
    /// this platform cannot tell". During the grace period: `true` only when
    /// every entry of `devices` is measurable, `false` when `devices` is
    /// empty.
    #[deprecated(note = "use `summary.devices[].measurable`")]
    pub measurable: bool,
    /// Whether any spill episode was observed. During the grace period:
    /// `true` when any entry of `devices` spilled.
    #[deprecated(note = "use `summary.devices[].spilled`")]
    pub spilled: bool,
    /// Number of successful spill observations folded into the report. `0`
    /// where spill is not measurable. During the grace period: the
    /// per-GPU observations summed over `devices`, so a run of `n` intervals
    /// on two GPUs reads `2n`, not the number of intervals.
    #[deprecated(note = "use `summary.devices[].observations`")]
    pub observations: u64,
    /// The first observation's shared-resident reading, in bytes: the
    /// baseline the growth threshold is measured against. `0` when nothing
    /// was observed, and on every backend but Windows `PDH`. During the
    /// grace period: the sum over `devices` of each GPU's first reading,
    /// which were not necessarily taken at the same instant.
    #[deprecated(note = "use `summary.devices[].baseline_shared_bytes`")]
    pub baseline_shared_bytes: u64,
    /// Highest shared-resident reading across the watch, in bytes: the GPU
    /// memory Windows moved out to system RAM (Task Manager's *Shared GPU
    /// memory*). `0` when nothing was observed, and on every backend but
    /// Windows `PDH`, where `measurable: false` marks the case. During the
    /// grace period: the maximum over `devices` of each GPU's peak, a reading
    /// that occurred, not the sum of peaks.
    #[deprecated(note = "use `summary.devices[].peak_shared_bytes`")]
    pub peak_shared_bytes: u64,
    /// Highest dedicated-resident reading across the watch, in bytes. `0`
    /// when nothing was observed. During the grace period: the maximum over
    /// `devices` of each GPU's peak.
    #[deprecated(note = "use `summary.devices[].peak_dedicated_bytes`")]
    pub peak_dedicated_bytes: u64,
    /// The adapter's dedicated VRAM capacity in bytes. `0` means unknown, not
    /// a real capacity. During the grace period: `0` when any entry of
    /// `devices` reads `0`, else the maximum over `devices`.
    #[deprecated(note = "use `summary.devices[].dedicated_limit_bytes`")]
    pub dedicated_limit_bytes: u64,
    /// Total duration of all spill episodes, in milliseconds. During the
    /// grace period: the sum of the per-GPU durations over `devices`, not wall
    /// time: two GPUs spilling over the same 5 s read 10 s.
    #[deprecated(note = "use `summary.devices[].total_spill_duration_ms`")]
    pub total_spill_duration_ms: u64,
    /// Every spill episode. Empty when no spill was observed. During the grace
    /// period: the episodes of all entries of `devices`, concatenated and
    /// ordered by start time, then by device index. Unattributed: an episode
    /// here does not say which GPU it was on; use `devices[].episodes` for
    /// that.
    #[deprecated(note = "use `summary.devices[].episodes`")]
    pub episodes: Vec<WatchSpillEpisode>,
    /// `hmn ps`'s one-snapshot verdict taken at attach. `true` means the
    /// baseline already includes a spill under way, which the episodes do not
    /// count. `null` when not measurable. During the grace period: `true`
    /// when any entry of `devices` is `true`, else `null` when any is
    /// `null`, else `false`; `null` when no used GPU is measurable, including
    /// when `devices` is empty.
    #[deprecated(note = "use `summary.devices[].spilling_at_attach`")]
    #[schemars(with = "Nullable<bool>")]
    pub spilling_at_attach: Option<bool>,
    /// One entry per watched process, summed over the GPUs it holds memory
    /// on. During the grace period: `baseline_used_bytes` is the sum at the
    /// process's first sample, over the GPUs it was on then;
    /// `peak_used_bytes` is the peak, over intervals, of the process's bytes
    /// summed over its GPUs, not the sum of per-GPU peaks. In an interval in
    /// which one of its GPUs failed the sum covers the GPUs that answered, so
    /// the peak is a lower bound when the run has a `gap` record.
    #[deprecated(note = "use `summary.pids`")]
    pub per_pid: Vec<WatchPidSummary>,
    /// One entry per GPU the watched processes used, in index order. Empty
    /// when no watched process used a GPU. A GPU the user named with
    /// `--device` but no watched process used is not listed, so its spill
    /// state is not in the record. Absent from `hmn_version` 0.2.16 and
    /// earlier. Not the `devices` of `scope.beyond_top`, which are the GPUs of
    /// the processes `--top` left out.
    pub devices: Vec<WatchDeviceSummary>,
    /// One entry per (process, GPU) pair seen, flat, in the order the
    /// processes were first watched, then by device index. A process on two
    /// GPUs has two entries. A pair stays here after its bytes drop to `0`.
    /// Absent from `hmn_version` 0.2.16 and earlier. Not the `selection.pids`
    /// list of IDs requested.
    pub pids: Vec<WatchPidDeviceSummary>,
    /// What the run could not see, over the whole run. Absent from
    /// `hmn_version` 0.2.16 and earlier.
    pub scope: WatchScope,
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

/// One GPU used by the watched processes, in `summary.devices[]`: the spill
/// report of that GPU and its peak load.
#[derive(Debug, Clone, JsonSchema)]
pub struct WatchDeviceSummary {
    /// Zero-based index of the GPU.
    pub device: u32,
    /// Model name of the GPU. `null` when the backend has no name. Named
    /// `device_name`, not `name`, so a `"name":` count still counts
    /// processes.
    #[schemars(with = "Nullable<String>")]
    pub device_name: Option<String>,
    /// Whether the spill tracker had a live measurement source on this GPU.
    /// `false` distinguishes "no spill because none occurred" from "no spill
    /// because this platform cannot tell".
    pub measurable: bool,
    /// Whether any spill episode was observed on this GPU.
    pub spilled: bool,
    /// Number of successful spill observations of this GPU. `0` where spill
    /// is not measurable.
    pub observations: u64,
    /// This GPU's first shared-resident reading, in bytes: the baseline the
    /// growth threshold is measured against. Like the other spill readings,
    /// it covers every process on the GPU, watched or not. `0` when nothing
    /// was observed, and on every backend but Windows `PDH`.
    pub baseline_shared_bytes: u64,
    /// Highest shared-resident reading of this GPU across the watch, over
    /// every process on it, in bytes: the GPU memory Windows moved out to
    /// system RAM (Task Manager's *Shared GPU memory*). `0` when nothing was
    /// observed, and on every backend but Windows `PDH`, where
    /// `measurable: false` marks the case.
    pub peak_shared_bytes: u64,
    /// Highest dedicated-resident reading of this GPU across the watch, over
    /// every process on it, watched or not, in bytes; `peak_used_bytes` is
    /// the watched processes' part. `0` when nothing was observed.
    pub peak_dedicated_bytes: u64,
    /// This GPU's dedicated VRAM capacity as the OS reports it, in bytes. On
    /// Windows it is `DXGI`'s `DedicatedVideoMemory`, which leaves out the
    /// memory the driver reserves, so it reads below `total_bytes`. `0` means
    /// unknown, not a real capacity.
    pub dedicated_limit_bytes: u64,
    /// Total duration of this GPU's spill episodes, in milliseconds.
    pub total_spill_duration_ms: u64,
    /// This GPU's spill episodes, in observation order. Empty when none was
    /// observed. The only place an episode is attributed to a GPU.
    pub episodes: Vec<WatchSpillEpisode>,
    /// `hmn ps`'s one-snapshot verdict for this GPU at attach. `true` means
    /// the baseline already includes a spill under way, which the episodes do
    /// not count. `null` when not measurable.
    #[schemars(with = "Nullable<bool>")]
    pub spilling_at_attach: Option<bool>,
    /// The peak, over intervals, of the watched processes' `used_bytes`
    /// summed on this GPU, in bytes.
    pub peak_used_bytes: u64,
    /// This GPU's size in bytes as the driver reports it, read once at
    /// attach: the `total_bytes` of `hmn --json`. Non-zero on Linux.
    pub total_bytes: u64,
}

/// End-of-watch peaks and baselines of one watched process, summed over its
/// GPUs, in the deprecated `summary.per_pid[]`.
#[derive(Debug, Clone, JsonSchema)]
pub struct WatchPidSummary {
    /// The process ID.
    pub pid: u32,
    /// The name from the most recent sample that resolved one, else the latest
    /// direct lookup's. `null` when none resolved.
    #[schemars(with = "Nullable<String>")]
    pub name: Option<String>,
    /// Committed bytes at the process's first sample, summed over the GPUs it
    /// was on then.
    pub baseline_used_bytes: u64,
    /// The peak, over intervals, of the process's committed bytes summed over
    /// its GPUs; in an interval with a failed GPU the sum covers the GPUs
    /// that answered, so it is a lower bound when the run has a `gap` record.
    pub peak_used_bytes: u64,
    /// Shared-resident bytes at the process's first sample, summed over the
    /// GPUs it was on then.
    pub baseline_shared_bytes: u64,
    /// The peak, over intervals, of the process's shared-resident bytes summed
    /// over its GPUs.
    pub peak_shared_bytes: u64,
    /// Whether this process was paged in at least one interval. `null` when
    /// spill was not measurable for this run.
    #[schemars(with = "Nullable<bool>")]
    pub paged: Option<bool>,
}

/// End-of-watch peaks and baselines of one watched process on one GPU, in
/// `summary.pids[]`.
#[derive(Debug, Clone, JsonSchema)]
pub struct WatchPidDeviceSummary {
    /// The process ID.
    pub pid: u32,
    /// The name from the most recent sample that resolved one, else the latest
    /// direct lookup's. `null` when none resolved.
    #[schemars(with = "Nullable<String>")]
    pub name: Option<String>,
    /// Zero-based index of the GPU of this entry. `null` for a process that
    /// was never listed on any GPU that answered (its bytes are then `0`).
    #[schemars(with = "Nullable<u32>")]
    pub device: Option<u32>,
    /// Committed bytes on this GPU at the pair's first reading: the
    /// process's first sample for a process on this GPU from the start, a
    /// later one for a pair that began later.
    pub baseline_used_bytes: u64,
    /// Highest committed reading on this GPU across the watch, in bytes.
    pub peak_used_bytes: u64,
    /// Shared-resident bytes on this GPU at the pair's first reading. `0` on
    /// every backend but Windows `PDH`.
    pub baseline_shared_bytes: u64,
    /// Highest shared-resident reading on this GPU across the watch, in bytes.
    /// `0` on every backend but Windows `PDH`.
    pub peak_shared_bytes: u64,
    /// Whether this process was paged on this GPU in at least one interval.
    /// `null` when spill was not measurable for this run. A pair stays in the
    /// list after its bytes drop to `0`.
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
