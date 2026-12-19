# afni-drive Roadmap

`afni-drive` is the unified Rust control plane for AFNI-family viewers. It must
drive both generations of applications:

- AFNI and its Rust successor afniru through the `DRIVE_AFNI` command family;
- AFNI SUMA and Sumaru through the DriveSuma command family.

The primary executable is `afni-drive`. `suma-drive` is the convenient
DriveSuma-compatible alias. Packaging may additionally install literal
`DriveSuma` and `plugout_drive` shims so existing scripts can replace the AFNI
binaries without editing their command lines.

Status: ✅ done · 🚧 in progress · ⬜ not started

## Compatibility Contracts

### `afni-drive`

The explicit, target-aware interface:

```text
afni-drive suma ...
afni-drive afni ...
afni-drive prompt ...
afni-drive session ...
afni-drive ui
```

Target selection is explicit. The program must not guess whether an ambiguous
`-com` string belongs to `DRIVE_AFNI` or DriveSuma.

### `suma-drive`

`suma-drive` accepts the legacy DriveSuma argument shape without a subcommand.
It must be able to drive either SUMA or Sumaru and remain suitable for existing
FATCAT/SUMA scripts.

Literal drop-in packaging under the case-sensitive name `DriveSuma` should run
the same frontend. The alias must preserve exit behavior, `-np`/`-npb`,
environment timeouts, ordered repeated `-com` blocks, echo options, pauses,
surface transfer, and query-output limitations.

### `plugout_drive`

The AFNI frontend must accept legacy quoted commands such as:

```text
plugout_drive -npb 12 -com 'SET_DICOM_XYZ 7 12 2' -quit
```

Literal drop-in packaging under `plugout_drive` should select the AFNI
frontend. It must preserve repeated `-com`, interactive stdin when `-quit` is
absent, `-host`, `-port`, `-maxwait`, `-name`, verbosity, named-port options,
acknowledgements, and meaningful exit status. TCP compatibility is required;
legacy shared memory is a separately tracked Unix-only compatibility item and
must not block the useful cross-platform release.

## Current Status

- [x] Drive SUMA and Sumaru with ordered DriveSuma commands.
- [x] Parse the legacy DriveSuma controller grammar in `afni-io`.
- [x] Send `show_surf` and `node_xyz` for all supported `afni-io` surface
  formats.
- [x] Replace X11/Motif `prompt_user` with a native Rust dialog and terminal
  fallback.
- [x] Exercise the FATCAT walkthrough through a separate Rust-driver script.
- [x] Move reusable DriveSuma parsing, NIML encoding, port calculation, TCP
  transport, binary surfaces, and surface loading into `afni-io`.
- [x] Remove obsolete local protocol wrapper modules.
- [x] Establish the `afni-drive` primary binary and `suma-drive` alias.
- [x] Pin the publishable `afni-io` dependency to GitHub while using an ignored
  local checkout override for co-development.
- [x] Add the explicit `afni-drive afni` frontend over legacy plugout TCP.

## Phase 1: Shared `DRIVE_AFNI` Command Language ✅

Implement the reusable command vocabulary in `afni-io`, using AFNI's
`README.driver`, `afni_driver.c`, and checked-in command fixtures as the
compatibility references. Live transcripts remain part of transport/client
conformance in Phases 2 and 3.

- [x] Add an `afni_io::drive_afni` module with a typed command AST, original
  source text, source spans, stable parse errors, and a lossless raw-command
  escape hatch.
- [x] Cover controller prefixes, window names, aliases, case rules, quoted
  arguments, compound option strings, and the complete static command table.
- [x] Record which commands are aliases and which may be registered dynamically
  by AFNI plugins.
- [x] Describe command capabilities and risk: query, state mutation, file I/O,
  process lifecycle, environment mutation, and arbitrary shell execution.
- [x] Keep unknown commands transmissible to legacy AFNI in raw compatibility
  mode; afniru must report known-but-unavailable and unknown commands clearly.
- [x] Build table-driven tests from AFNI examples and checked-in fixtures.

The shared crate parses protocol syntax. It does not execute commands or know
about egui widgets.

## Phase 2: Legacy AFNI Plugout Transport 🚧

Implement the reusable plugout protocol in `afni-io`.

- [x] Reproduce AFNI's named control/data port selection using the existing
  `talk::Ports` table and environment handling.
- [x] Implement the legacy two-stage TCP handshake: control connection,
  `PONAME`/`IOCHAN` registration, data connection, NUL-terminated
  `DRIVE_AFNI` commands, and four-byte acknowledgements.
- [x] Provide bounded connect/read/write timeouts and explicit protocol-state
  errors.
- [x] Implement reusable client and server-side state machines. The client is
  used by `afni-drive`; the server side lets afniru accept the official
  `plugout_drive` program without duplicating the handshake.
- [x] Test fragmentation, premature close, malformed registration, bad ACKs,
  port collisions, timeouts, reconnects, and command ordering with mock peers.
- [ ] Validate the TCP client against a live AFNI instance.
- [ ] Validate the server against AFNI's official `plugout_drive` executable.
- [ ] Decide whether Unix shared-memory compatibility is worth a feature-gated
  implementation. Never emulate `-shm` silently with different semantics.

AFNI NIML remains a second transport for the same `DRIVE_AFNI` command text.
Reuse `afni_io::talk::drive_afni_element` and processing-instruction encoding.

## Phase 3: AFNI/Afniru Frontend And Drop-In CLI 🚧

- [x] Implement `afni-drive afni` over legacy plugout TCP.
- [ ] Advance the published `afni-io` Git revision after `drive_afni` and
  `plugout` land on its main branch; local development currently uses the
  ignored sibling path override.
- [ ] Add an explicit AFNI NIML transport option for the same command values.
- [ ] Add the legacy `plugout_drive` option grammar and interactive stdin mode.
- [x] Preserve raw command passthrough so AFNI plugins continue to work.
- [ ] Add command files/stdin, transcripts, dry-run inspection, and stable
  machine-readable status as extensions that do not alter legacy behavior.
- [ ] Add an opt-in installed `plugout_drive` shim selecting the AFNI frontend.
- [ ] Add an opt-in installed `DriveSuma` shim selecting the `suma-drive`
  frontend.
- [ ] Test representative AFNI scripts including `@DriveAfni`, image capture,
  coordinate queries, overlays, graphs, InstaCorr, and shutdown.
- [ ] Document commands whose output belongs to the viewer process or
  `SET_OUTPLUG` rather than the driver socket.

Drop-in means existing invocations parse and reach the correct receiver with
the correct wire behavior. It does not mean afniru or Sumaru already implement
every command understood by their C predecessors.

## Phase 4: Multi-Instance Sumaru Supervision ⬜

Sumaru remains one viewer per process. `afni-drive session` supplies the
SUMA-style multi-viewer experience by supervising independent Sumaru children.

- [ ] Launch one Sumaru child per logical viewer (`A`–`F`) on distinct AFNI
  port blocs and wait for listener readiness.
- [ ] Maintain an atomically written registry with session ID, logical viewer,
  PID plus PID-reuse protection, port bloc, launch arguments, creation time,
  primary viewer, and ownership token.
- [ ] Route `-viewer A` through the registry while retaining direct
  `-np`/`-npb`/`--port` addressing.
- [ ] Default untargeted commands to one designated primary viewer. Require an
  explicit broadcast flag for mutating commands.
- [ ] Add `session list`, `status`, `spawn`, `close`, and stale-entry cleanup.
- [ ] Capture and label child stdout/stderr so viewer-produced output such as
  `get_label` remains observable.
- [ ] Never signal a process based only on a stale PID. Graceful close comes
  first; forced termination is explicit and ownership-checked.
- [ ] Test mock children, port collisions, startup failure, stale state, and
  two real Sumaru instances driven independently.

This is separate from linked Sumaru sessions; supervised viewers are
independent unless the user explicitly links them.

## Phase 5: Afniru Receiver Compatibility ⬜

Afniru owns execution semantics; it consumes the shared parser and transports.

- [ ] Translate shared `DriveAfniCommand` values into afniru's UI-independent
  session actions and render/export requests.
- [ ] Accept both AFNI NIML `DRIVE_AFNI` forms and the legacy plugout handshake.
- [ ] Implement the figure path first: datasets/sub-bricks, coordinates,
  overlays, thresholds, color bars, image layout, redraw, save, and quit.
- [ ] Add interactive/query commands, graphs, sessions/controllers, and output
  routing next; analysis/data commands follow.
- [ ] Preserve afniru's explicit security policy. Remote clients do not receive
  AFNI's arbitrary `SYSTEM`, unrestricted environment mutation, or unrestricted
  file access.
- [ ] Compare final state, query values, selected slices/sub-bricks, and saved
  pixels with AFNI for equivalent command sequences.

The detailed receiver implementation remains in afniru's Milestones 11 and 12.

## Phase 6: Persistent Controller UI ⬜

After both protocol adapters and capability descriptions are stable, consider
`afni-drive ui` as an optional egui application:

- [ ] Discover or attach to AFNI-family targets and show protocol/capabilities.
- [ ] Provide forms for common cross-viewer actions plus raw target-specific
  consoles.
- [ ] Display connection state, sessions, children, transcripts, replies, and
  errors without exposing raw binary payloads by default.
- [ ] Keep the one-shot `prompt` command on native `rfd`; do not require the
  egui controller for demo-script prompts.

## Crate Responsibilities

### `afni-io`

Owns reusable AFNI/SUMA representation and protocol behavior:

- named ports and port blocs;
- NIML parsing, framing, and message builders;
- DriveSuma grammar, wire codec, TCP session, and surface transfer;
- `DRIVE_AFNI` grammar and command descriptions;
- legacy plugout client/server handshake and acknowledgements;
- surface, dataset, ROI, spec, volume, and other AFNI/SUMA file formats.

### `afni-core`

Owns file-neutral scientific models and algorithms. It must not gain file
parsing, sockets, GUI code, or process launching. A scientific operation may
belong there; a driver command or transport does not.

### `afni-drive`

Owns user and operating-system policy:

- command tree and compatibility frontends;
- target selection, capability routing, and raw passthrough policy;
- native/terminal prompts;
- ordered execution, transcripts, and output destinations;
- child-process launch, ownership, registry, and lifecycle;
- optional persistent controller UI.

### AFNI-family applications

AFNI and SUMA remain compatibility references and execute their existing
languages. Afniru and Sumaru own translation from received commands into their
application state; the driver never simulates GUI clicks.

## Security Rules

- Bind new receiver endpoints to loopback by default.
- Treat NIML and legacy plugout TCP as unauthenticated plaintext protocols.
- Require explicit unsafe-network configuration before non-loopback binding.
- Classify and gate shell execution, environment changes, file reads/writes,
  process termination, and broadcast mutations.
- Bound message size, queues, clients, output dimensions, and timeouts.
- Do not present an ACK as proof that a receiver completed a semantic action.

## Definition Of Unified Drop-In Completion

The compatibility milestone is complete when:

- the installed `DriveSuma` shim can replace AFNI's program in representative
  scripts and drive both SUMA and Sumaru;
- the installed `plugout_drive` shim can replace AFNI's program for the TCP
  workflow and drive AFNI;
- the same AFNI command sequences can drive afniru for every command marked
  implemented in its generated compatibility table;
- legacy flags, ports, ordering, timeouts, acknowledgements, output ownership,
  and exit status have conformance tests;
- unsupported receiver semantics are reported honestly rather than silently
  succeeding;
- `afni-drive`, `suma-drive`, and the compatibility shims all reuse the same
  library implementation.
