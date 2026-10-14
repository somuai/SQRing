# Reproducible shard topology (2026-10-14)

## Existing behavior and decision

The configured HTTP server already accepts `shard_count` in its deployment
JSON; omission defaults to one. **Gateway stdio mode differs:** it uses the
available-core convenience constructor, so its shard count and effective
quotas vary by host. Per-process record, agent, and accounted-byte caps are
partitioned deterministically by quotient and remainder, with the remainder
assigned to lower shard IDs. Persistent state binds its shard topology and
cannot be reopened with a different count.

Add explicit gateway CLI overrides for shard count and the three process
caps, preserving the previous defaults when omitted. Require all demo and
measurement configs to state them explicitly; amend pre-registration and
test uneven partition results for two counts.

## Alternatives rejected

- Change the configured-server default: unnecessary for reproducibility
  because it is already one; changing it risks persistent topology
  incompatibility.
- Derive the number of shards from available CPUs: rejected for benchmark
  comparability because host CPU count changes the effective per-shard quota.
