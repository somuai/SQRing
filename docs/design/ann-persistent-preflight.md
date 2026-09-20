# Persistent ANN preflight without derived-index rebuilds

## Problem

`PersistentMemory::commit_with_checkpoint_threshold` validates every mutation
against a copy before appending it to the WAL. The copy was created with
`MemoryStore::from_image`, whose recovery contract rebuilds all derived ANN
indexes. Once an agent crossed the ANN activation threshold, every persistent
write therefore rebuilt that agent's complete HNSW index before the
authoritative store performed its normal incremental insert.

A local diagnostic with 1,001 existing 1,536-dimensional vectors measured 20
direct `MemoryStore::record` calls between 468 and 690 microseconds, with no
increasing trend. This isolates the rebuild cost to persistence preflight, not
the authoritative memory write path.

## Design

Add an explicit validation-copy constructor to `sqring-memory`. It performs
the same image validation and reconstructs the same authoritative records,
embeddings, dimensions, cache entries, IDs, and limits as normal recovery, but
does not build or maintain rebuildable ANN indexes. The persistent preflight
uses this constructor, applies the candidate operation, computes the expected
result, and checks snapshot capacity exactly as before.

Normal `MemoryStore::new`, snapshot/WAL recovery, and the authoritative
`PersistentMemory` store continue to maintain ANN indexes. After the WAL append
succeeds, applying the operation to the authoritative store therefore performs
the existing incremental `Index::add` operation. A failed append still leaves
the authoritative store unchanged.

This is safe because ANN state is derived acceleration state. Mutation
validation and mutation results depend only on authoritative records,
embeddings, dimensions, cache entries, IDs, and configured limits. An ANN add
failure already degrades to exact search rather than making the memory write
invalid, so omitting ANN maintenance from the validation copy cannot admit a
mutation that the authoritative data model would reject.

## Preserved ordering and guarantees

1. Purge expired authoritative cache state.
2. Export and fully validate an authoritative-data copy.
3. Apply the candidate mutation to that copy and verify snapshot capacity.
4. Publish any required checkpoint of the already acknowledged prefix.
5. Append and synchronize the WAL frame.
6. Apply the same mutation to the authoritative store and incrementally update
   its ANN index.

The change does not alter WAL framing, append/fsync ordering, snapshot
publication, crash recovery, or the invariant check comparing preflight and
authoritative mutation results.

## Alternatives considered

- **Clone the live ANN index into the preflight copy.** Rejected because the
  USearch index is not cheaply cloneable and copying it would retain a
  per-mutation cost proportional to index size.
- **Mutate the authoritative store before the durable append and roll back on
  failure.** Rejected because rollback would need to cover every data and
  derived-index mutation and would weaken the simple durability boundary.
- **Validate only the incoming fields.** Rejected because image reconstruction
  also verifies state-dependent invariants such as record IDs, per-agent
  retention, dimensions, cache bounds, and snapshot capacity.
- **Raise benchmark timeouts.** Rejected because it hides a production write
  amplification defect rather than changing its asymptotic behavior.

## Verification

- A memory-layer test proves validation copies enforce authoritative image and
  mutation rules while never activating ANN maintenance.
- A persistence-layer regression test writes through an already-active ANN
  index and verifies the authoritative index remains active and retrieves the
  newly written record.
- The same 20-call, 1,536-dimensional diagnostic is rerun through persistent
  `memory_record`, printing every individual call time.
