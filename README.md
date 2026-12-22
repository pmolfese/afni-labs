# AFNI Labs

AFNI Labs brings together six Rust packages for working with [AFNI and SUMA](https://afni.nimh.nih.gov/)
neuroimaging data. Explore cortical surfaces in 3D, browse MRI slices, script a
viewer session, or use the same file readers and analysis tools in your own code.
One clone gives you all six packages. Cargo builds just the ones you select
and their dependencies.

[Sumaru](#sumaru) · [afniru](#afniru) · [afni-drive](#afni-drive) · [afni-core](#afni-core) · [afni-io](#afni-io) · [afni-gpu](#afni-gpu) · [Development](#development)

[Learn neuroimaging in Rust](https://pmolfese.github.io/afni-labs/) through 15 interactive lessons with side-by-side AFNI C and Rust examples. See the [guide sources](website/) for local setup.

## Sumaru

**Sumaru is an experimental, GPU-accelerated viewer for SUMA-style neuroimaging data.**
Open a cortical surface, color it with a statistical overlay, and bring in
anatomical slices to check how the surface lines up with the volume.

![Sumaru displaying a thresholded statistical overlay on an inflated cortical surface](apps/sumaru/docs/images/hero-surface-overlay.png)

### Clone, build, and run Sumaru

You'll need Git, [Rust and Cargo](https://www.rust-lang.org/tools/install)
(Rust 1.99 or newer), and a graphics adapter for the viewer. On Linux, see the
[system packages used in CI](.circleci/config.yml).

The following commands build Sumaru and open a left-hemisphere surface with
a matching overlay. Both files come with the repository.

```sh
git clone https://github.com/pmolfese/afni-labs.git
cd afni-labs
cargo build --release --locked -p sumaru
./target/release/sumaru \
  --surface apps/sumaru/testing/fs_lowres_std-lh.gii \
  --overlay apps/sumaru/testing/ISC_lh_theta_neg.niml.dset
```

**Try it out.** Drag with the left mouse button to rotate the surface.
Scroll to zoom, then right-click a node to inspect its overlay value.
Press **Shift+V** to toggle the overlay and **Space** to reset the camera.

### Open your own data

Run the following commands from the `afni-labs` directory. Use the first to
open an empty viewer, or replace the example paths with your own files.

```sh
./target/release/sumaru
./target/release/sumaru --surface lh.white.gii --overlay stats.niml.dset
./target/release/sumaru --spec subject_both.spec --volume anat.nii.gz
./target/release/sumaru align --fixed anat.nii.gz --moving epi.nii.gz
```

If your AFNI programs live in `~/abin` and that directory is on your `PATH`,
copy the executable there with `cp target/release/sumaru ~/abin/`. You can
then run `sumaru` from any directory.

### Explore the viewer

- Open GIFTI or native FreeSurfer surfaces and switch between states in a
  SUMA `.spec` file. View both hemispheres together or side by side.
- Adjust the threshold and color range of a `.niml.dset` or `.gii.dset`
  overlay independently. Draw regions of interest or load existing `.niml.roi` files.
- Select a node to examine its timecourse, or use InstaCorr to explore how
  its signal correlates with the rest of the surface.
- Connect to a running AFNI or SUMA session over NIML to exchange selections,
  surface geometry, and overlay colors.

| Volume slices | Paired hemispheres |
| --- | --- |
| ![Axial, coronal, and sagittal slice planes in Sumaru](apps/sumaru/docs/images/volume-slices.png) | ![Both hemispheres in Sumaru's open layout](apps/sumaru/docs/images/paired-hemispheres.png) |

Sumaru is research software. SUMA compatibility is still incomplete. Check
results against familiar tools when you try a new workflow.

[Sumaru README](apps/sumaru/README.md) · [Quickstart](apps/sumaru/docs/quickstart.md) · [Viewer controls](apps/sumaru/README.md#viewer-controls) · [Timecourses](apps/sumaru/README.md#timecourse-mode) · [Alignment](apps/sumaru/README.md#volume-alignment-and-refinement)

## afniru

**Explore MRI volumes in linked 2D slice views.** `afniru` brings AFNI-style
underlays, overlays, thresholding, and cluster tools into one window.
Start with the built-in phantom and simulated statistical map. You can
also drop an AFNI or NIfTI dataset onto the window.

```sh
cargo run -p afniru --release -- --demo
```

![afniru showing the built-in demo volume and statistical overlay](apps/afniru/tests/snapshots/shell_demo_dark.png)

To open your own data, replace `--demo` with `anat+orig.HEAD` or a pair of
files such as `T1.nii.gz func.nii.gz`. The first file is the underlay.

[afniru README](apps/afniru/README.md) · [Processing rail](apps/afniru/docs/PROCESSING_RAIL.md)

## afni-drive

**Control viewers from a terminal or script.** `afni-drive` sends commands
to AFNI over the plugout protocol and to SUMA or Sumaru over NIML. It also
builds `suma-drive`, a shortcut for `afni-drive suma`.

Preview the NIML for two viewer keystrokes without connecting to a running viewer.

```sh
cargo run -p afni-drive -- suma --dry-run -echo_nel_stdout \
  -com viewer_cont -key t -key .
```

[Driver examples](apps/afni-drive/README.md) · [Sumaru command support](apps/sumaru/docs/DRIVESUMA.md)

## afni-core

**Use the viewers' analysis routines in your own Rust code.** `afni-core`
works with decoded data, independently of file formats and graphics. It
provides statistical conversions, color maps, thresholds, surface and volume
clustering, regions of interest, and time series analysis.

To use the library in another Rust project, add it to `Cargo.toml`.

```toml
[dependencies]
afni-core = { git = "https://github.com/pmolfese/afni-labs" }
```

This example uses the sample overlay's `Ttest(48)` metadata to convert a
t statistic of 2.5 to a two-sided p-value of 0.0159.

```rust
use afni_core::stat::StatSpec;
use afni_core::stats::{Tail, p_value};

fn main() -> afni_core::Result<()> {
    let spec = StatSpec::parse("Ttest(48)").unwrap();
    let p = p_value(&spec, 2.5, Tail::TwoSided)?.p();
    println!("Two-sided p = {p:.4}");
    Ok(())
}
```

[Library examples](crates/afni-core/README.md) · [Differences from AFNI](crates/afni-core/docs/DIFFERENCES_FROM_AFNI.md)

## afni-io

**Read and write AFNI and SUMA files in Rust.** `afni-io` handles HEAD/BRIK,
NIfTI, GIFTI, NIML, and 1D files. Its adapters turn file metadata into
`afni-core` types. The optional `talk` feature provides the communication
protocols used by `afni-drive`.

To use the readers in another Rust project, add this dependency to `Cargo.toml`.

```toml
[dependencies]
afni-io = { git = "https://github.com/pmolfese/afni-labs" }
```

From the AFNI Labs workspace, inspect the Sumaru sample overlay without
opening a viewer.

```sh
cargo run -p afni-io --example inspect -- apps/sumaru/testing/ISC_lh_theta_neg.niml.dset
```

Look for 10,242 nodes and 12 columns. The first two columns are the
`Grp_HV` values and their `Grp_HV t` statistics.

[Supported formats and examples](crates/afni-io/README.md) · [AFNI C API crosswalk](crates/afni-io/docs/AFNI_C_API_CROSSWALK.md)

## afni-gpu

[`afni-register`](crates/afni-gpu/README.md) fits same-contrast volumes,
resamples the source and carries scanner-RAS cortical meshes into the
base space. The experimental affine and nonlinear solvers live in
`afni-core`. The `afni-gpu` crate runs their candidate scoring and
resampling on native wgpu compute devices. Use `--qwarp --hermite` for
the multiscale fit with strain penalties and GPU surface mapping.
[Registration measurements](crates/afni-gpu/BENCHMARKS.md) compare both
nonlinear modes with AFNI.

## Development

Run commands from the workspace root. The [root manifest](Cargo.toml)
defines shared dependencies and lints. Both viewers build against the local
libraries, so you can change a reader or algorithm and test its consumers in
the same checkout. The [architecture tests](crates/afni-core/tests/dependency_direction.rs)
keep file parsing and graphics out of `afni-core`. Commit the shared
`Cargo.lock` with dependency changes.

```sh
cargo build --workspace --release --locked
cargo fmt-all -- --check
cargo check-all --locked
cargo clippy --workspace --all-features --all-targets --locked
cargo test-all --locked
cargo test --workspace --all-features --doc --locked
```

The release build puts the executables in `target/release/`. To install
just one package, use `cargo install --locked --path apps/sumaru`, replacing
`apps/sumaru` with `apps/afniru` or `apps/afni-drive` as needed.

The [workspace aliases](.cargo/config.toml) work from member directories too.
For focused tests, run `cargo test -p sumaru`, `cargo test -p afni-core`, or
`cargo test -p afni-io --features talk`. The full suite uses localhost sockets
and a graphics adapter for snapshots. Some optional tests require AFNI or
external datasets. Keep private data outside Git. See the [fixture guide](crates/afni-io/tests/data/README.md).

### Package releases

Local path dependencies also specify a registry version. For a crates.io
release, publish `afni-core` first, then `afni-io`, then the applications
that use those versions. Update the root version requirements when a consumer
needs a new library release. Check each package with
`cargo publish --dry-run -p PACKAGE` before publishing it. Sumaru currently
uses a Git dependency on `gifti-rs` and needs a compatible registry dependency
before it can ship on crates.io.

Each package retains its own version, Rust requirements, and license. See
the individual package manifests and license files for details.
