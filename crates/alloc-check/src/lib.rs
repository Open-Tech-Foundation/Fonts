//! Tests that count heap allocations, in their own crate because a counting
//! global allocator needs `unsafe`, which the published crates forbid. The
//! tests are in `tests/`; this library is empty.
