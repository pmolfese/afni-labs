# afni-drive

`afni-drive` is a unified Rust command driver for AFNI-family viewers. Its
targets are AFNI, afniru, AFNI SUMA, and Sumaru. The working implementation
drives AFNI/afniru through legacy plugout TCP, drives SUMA/Sumaru through the
`SUMA_DRIVESUMA_NIML` protocol, and provides a native Rust replacement for
demo-script `prompt_user` dialogs.

Two executables are built today:

- `afni-drive`, the target-aware command tree;
- `suma-drive`, the DriveSuma-compatible alias for `afni-drive suma`.

Literal `DriveSuma`/`plugout_drive` installation shims and afniru's receiver
implementation are planned in [`afni-drive_ROADMAP.md`](afni-drive_ROADMAP.md).

The current milestone covers the FATCAT walkthrough, ordered command execution,
surface and coordinate transfer (`show_surf` and `node_xyz` for GIfTI,
FreeSurfer, paired 1D/Vec and SureFit, OBJ, PLY, STL, MNI OBJ, BrainVoyager,
BYU, OpenDX, and Open Inventor meshes), query-command transmission, and the complete
shared controller-option parser used by legacy `surf_cont`, `viewer_cont`,
`object_cont`, and `recorder_cont` commands. This includes masks, recorder
actions, viewer geometry, rendering/transparency modes, controller help and
widget snapshots, SUMA environment settings, and inline fixed/mobile NIML
display objects. Unsupported options fail explicitly instead of being silently
dropped.

## Build

The manifest pins `afni-io` to a Git commit from its `main` branch. For local
co-development, this checkout has an ignored `.cargo/config.toml` path override
that uses the sibling `../afni-io` checkout without changing the publishable
manifest or lockfile. The pin must be advanced after the new `drive_afni` and
`plugout` modules land on `afni-io` main; until then this new frontend requires
the sibling override:

```sh
cargo build --release --bins
```

The executables are `target/release/afni-drive` and
`target/release/suma-drive`. The crate is an independent repository, while
`afni-io` owns reusable protocol and file-format behavior. This crate supplies
target selection, outer command-line and environment handling, ordered
execution, prompting, output behavior, and process-facing policy.

## Drive a viewer

Start either receiver on the same port bloc:

```sh
sumaru --surface surf.gii --niml-compat -npb 12
# or: suma -niml -npb 12
```

Use the unified command:

```sh
afni-drive suma -npb 12 \
  -com surf_cont -surf_label Net_000.gii \
  -load_dset Net_000.cols.niml.dset \
  -switch_cmap ROI_i32 -Dim 0.3
```

Or use the compatibility alias without a target subcommand:

```sh
suma-drive -npb 12 \
  -com surf_cont -surf_label Net_000.gii \
  -load_dset Net_000.cols.niml.dset
```

Inspect the generated NIML without connecting:

```sh
suma-drive --dry-run -echo_nel_stdout \
  -com viewer_cont -key t -key .
```

## Drive AFNI or afniru

AFNI must have plugouts enabled, for example with `-yesplugouts` or the
corresponding AFNI environment setting. Commands are parsed by
`afni_io::drive_afni` and sent through the portable TCP plugout transport:

```sh
afni-drive afni -npb 12 \
  -com 'OPEN_WINDOW A.axialimage' \
  -com 'SET_DICOM_XYZ A 7 12 2' \
  -com 'REDRAW'
```

Each `-com` value is one quoted shell argument. The optional `DRIVE_AFNI `
prefix is accepted and removed before transmission. Unknown commands remain
byte-for-byte transmissible so dynamically registered AFNI plugins continue
to work. Use `--control-port` and `--data-port` for explicit ports, or inspect
the normalized wire command text without connecting:

```sh
afni-drive afni --dry-run -com 'DRIVE_AFNI REDRAW'
```

This is the explicit target-aware frontend. Matching every historical
`plugout_drive` option and its interactive stdin mode is the next, separate
drop-in compatibility milestone.

## Native prompt replacement

The `prompt` command replaces the X11/Motif `prompt_user` calls used by AFNI
demo scripts. It uses a native platform dialog through `rfd`, with a terminal
fallback:

```tcsh
set answer = `afni-drive prompt --pause "Continue to the next example?"`
if ("$answer" != "1") exit 1
```

Use `--terminal` for SSH and headless sessions.

The Rust-driver variant of the Sumaru FATCAT harness accepts a development
binary through `SUMA_DRIVE_BIN` (and retains `DRIVESUMA_BIN` as a fallback):

```tcsh
setenv SUMA_DRIVE_BIN "/path/to/afni-drive/target/release/suma-drive"
```

## Compatibility policy

The default is authentic DriveSuma wire behavior. The sender does not need to
know which viewer is listening. A command supported only by SUMA is still sent
to SUMA; Sumaru decides what its compatibility listener can apply.

`get_label` follows an important legacy detail: the driven viewer prints the
selection text from its own process; it does not return that text on the
DriveSuma socket. A standalone `suma-drive -com get_label` therefore triggers
the output in SUMA or Sumaru's stdout. A future supervised session can capture
stdout from the Sumaru child processes it owns.

Sumaru remains a one-viewer-per-process application. Planned multi-viewer
compatibility belongs in the driver: `afni-drive session` will supervise
independent Sumaru processes on distinct AFNI port blocs and route logical
viewer targets to them. That process supervision is separate from opt-in
linked Sumaru sessions that synchronize picks or controller state.
