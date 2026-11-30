# `hmn watch --json` schema

`hmn-watch.schema.json` is a JSON Schema (draft 2020-12) for the records
`hmn watch --json` writes: `start`, `sample`, `gap` and `summary`, one per
line, told apart by their `kind` key. Each record's keys, units and the cases
in which a key is `null` are in the schema's `description`s.

It is a proposal until the maintainer agrees. It describes the v0.2.16
records plus the multi-GPU additions under discussion (a `device` on every
sample, the `gap` record, `summary.devices[]` and `summary.pids[]`, and a
`scope` object). Keys the proposal replaces are kept and marked
`"deprecated": true`, each with its defined value for the grace period.

## Generated, never hand-edited

The schema is generated from the documented Rust types in
`src/bin/hmn/records.rs`, compiled only with the off-by-default `schema`
feature. The types are not yet wired to the writers in `watch.rs` and
`spill.rs`, which stay hand-written. The unit test
`watch_schema_matches_the_committed_file` fails when the committed file
differs from what the types generate.

To regenerate after changing the types:

```text
HMN_WRITE_SCHEMA=1 cargo test --features schema --bin hmn watch_schema
```

## Reading it

- A key the writers always emit is `required`. A key that is always present
  but may be `null` is `required` and its type includes `"null"`.
- The schema describes streams written by the release that adds the new keys
  (`sampled_device_count`, `scope`, `sample.device`, `devices`, `pids`, the
  `gap` record, `selection.devices`). Older streams validate against the
  v0.2.16 schema, the first commit of this change (`ec6e451`), not against
  this file.
- The schema never sets `additionalProperties: false`: a reader ignores keys
  it does not know. It also ignores a record whose `kind` it does not know
  and a `selection.mode` it does not know. `gap` shows why: a new kind is not
  covered by "ignore unknown keys".
- A process on several GPUs has one `sample` row per GPU. Key rows by
  `(pid, device)`, never by `(t_ms, pid)`.
- Old keys keep their meaning per row, and the old summary keys are
  deprecated aggregates over `summary.devices` (each rule is in the key's
  description). That transparency holds under an explicit `--device N` only:
  the default of v0.2.16 was `--device 0`, and a run without the flag now
  samples every GPU. Even under `--device N`, a GPU no watched process uses is
  not in `summary.devices`, so the top-level spill keys do not carry its
  GPU-wide signal.
- Byte counts and timestamps are non-negative integers (`format: uint64`);
  deltas are signed (`format: int64`).
