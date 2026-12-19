# AFNI Labs

One Cargo workspace for AFNI and SUMA file formats, analysis, interactive
viewers and command-line control. All five packages build from this checkout.
Each package has its own version, Rust requirements and license.

| Package | What it provides |
| --- | --- |
| [afni-core](crates/afni-core) | File-independent statistics, colors, thresholds, clusters, time series and ROIs |
| [afni-io](crates/afni-io) | AFNI, NIfTI, GIfTI and NIML formats, adapters to core types and optional AFNI/SUMA communication |
| [afniru](apps/afniru) | Interactive volume and slice viewer |
| [sumaru](apps/sumaru) | Surface and volume viewer, including manual alignment |
| [afni-drive](apps/afni-drive) | The `afni-drive` driver and its `suma-drive` compatibility command |

## Build and run

Use Rust 1.99 or newer for the full workspace. Run these commands from the
directory containing this README. On Linux, see the [CircleCI job](.circleci/config.yml)
for windowing and graphics dependencies.

```sh
cargo build --workspace --locked
cargo run -p afniru -- --demo
cargo inspect apps/sumaru/testing/rh.white.gii
cargo surface apps/sumaru/testing/rh.white.gii
cargo run -p sumaru -- align
cargo run -p afni-drive -- --help
cargo run -p afni-drive --bin suma-drive -- --help
```

To build all four executables in `target/release/`, run
`cargo build --workspace --release --locked`. To install an individual
application into Cargo's bin directory, choose its path.

```sh
cargo install --locked --path apps/afni-drive
cargo install --locked --path apps/afniru
cargo install --locked --path apps/sumaru
```

## Develop

The [root manifest](Cargo.toml) defines the members, shared dependencies
and lint policy. Change a library here and its consumers use the new code
on their next build. Commit the shared root `Cargo.lock` with dependency
changes. Keep file parsing and communication in `afni-io` and pure algorithms
in `afni-core`. The [architecture tests](crates/afni-core/tests/dependency_direction.rs)
guard this boundary.

```sh
cargo test -p afni-core
cargo test -p afni-io --features talk
cargo fmt-all -- --check
cargo check-all --locked
cargo clippy --workspace --all-features --all-targets --locked
cargo test-all --locked
cargo test --workspace --all-features --doc --locked
```

The [workspace aliases](.cargo/config.toml) work from member directories too.
Use `cargo test -p sumaru` or `cargo test -p afniru` for a single viewer.
The full suite uses localhost sockets and a graphics adapter for snapshots.
Some optional tests require AFNI or external datasets. Keep private reference
data outside Git. See the [I/O fixture guide](crates/afni-io/tests/data/README.md)
and the [Sumaru guide](apps/sumaru/docs/index.md).

## Package releases

Local path dependencies also specify a registry version. For a crates.io
release, publish `afni-core` first, then `afni-io`, then the applications
that use those versions. Update the root version requirements when a consumer
needs a new library release. Check each package with
`cargo publish --dry-run -p PACKAGE` before publishing it. Sumaru currently
uses a Git dependency on `gifti-rs` and needs a compatible registry dependency
before it can ship on crates.io.

The package manifests and license files retain the original licensing terms.
