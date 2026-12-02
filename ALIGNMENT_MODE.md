# Alignment mode: slab EPI to whole-brain anatomy

Status: **Phase 4A refinement and an initial Phase 4B native backend are implemented**, 2026-12-02. Manual placement seeds bounded rigid searches using AFNI or the published afni-core cost kernels. Before/After review, movement summaries, collapsible controls and AFNI matrix exports are available. Synthetic recovery and actual AFNI matrix application pass; the supplied 7T data passes an integration smoke check, but held-out alignment-quality validation remains open. Session save/restore and layout persistence remain deferred to Phase 5.
## Milestone status

| Phase | Implemented | Still required before closing the phase |
| --- | --- | --- |
| 0 — geometry and data foundations | Explicit NIfTI/AFNI frame selection; validity-aware sampling; affine validation; synthetic geometry/frame tests; Metal CPU/GPU conformance | Representative real 7T slab fixtures and documented memory/performance measurements |
| 1 — launch and in-memory state | `sumaru align`; two-volume shared state; async loading; single four-view window with resizable controls sidebar; default layout | Broader monitor/DPI testing; persistence moved to Phase 5 |
| 2 — linked slices | Axial/sagittal/coronal views; physical orientation/aspect; shared crosshair; pan/zoom/scroll; Transparency, Edges and true Checkerboard; EPI translation by dragging in any slice | Real-data interaction/QC validation and profiling of large-volume reslicing |
| 3 — 3D and manual positioning | Joint two-volume ray casting; independent appearance; 6-DOF controls; 3D and 2D translation; axis constraints; toggleable Translate/Rotate; draggable R/A/S rotation rings; undo/redo/reset | Draggable translation handles, crop/clip controls, richer rendering, and measured responsiveness on target 7T datasets |
| 4A/4B — cost functions and refinement **(current)** | AFNI and native afni-core backends; 11 costs; bounded rigid search; cancellation; overlap guards; persistent Before/After comparison; movement summary; accept/reject/undo | Held-out real 7T QC, broader performance/metric validation, supplied masks and multiresolution native search |
| 5 — persistence and export **(partial; sessions later)** | RAS JSON with provenance; native-obliquity-aware AFNI `.aff12.1D` and AEA pre-matrix `.1D` exports; actual AFNI application tests | Session save/restore, layout persistence and resampled-volume export |
| 6 — release validation | Automated geometry, loading, interaction and render tests; actual UI preview; first native launch | Held-out real EPI QC, performance, monitor/input edge cases and final documentation |

The current checkpoint is validating the implemented refinement on representative slab EPI. Session save/restore and layout persistence do not block that work. AFNI matrix export was brought forward at user request.

## Phase 4A implementation — seeded AFNI refinement

- **Backend:** discover `3dAllineate` on PATH or in `~/abin`, verify required options before each job, and record the reported AFNI version. An unavailable backend leaves manual alignment usable and exposes Recheck AFNI. There is no silent native fallback.
- **Costs:** LPC (initial EPI/T1 choice), LPA, LPC+, LPA+, NMI, MI, absolute correlation (`ls`), multiplicative/additive/unsymmetric correlation ratios (`crM`, `crA`, `crU`) and Hellinger (`hel`). All 11 are exposed on both backends. LPC+/LPA+ are composite costs; the staged LPC+ZZ/LPA+ZZ strategies are not implemented. Lower is better; results identify the backend and metric actually used. Raw scores across backends or metrics are not interchangeable.
- **Seed and bounds:** snapshot the accepted/manual pose and immutable selected-frame data. Default search is ±5 mm and ±5° around the manually positioned EPI center. Zero locks all translations or all rotations; use Evaluate current alignment when both are locked. No center-of-mass matching or coarse global search.
- **Geometry:** explicitly reslice temporary cardinal working copies in centered RAS coordinates (default 2 mm, adjustable 0.25–5 mm). AFNI's implicit handling of oblique headers failed the first conformance test, so header-only seeding is not used. Original data, transforms and files remain unchanged. Working grids are limited to 64 million voxels each; increase spacing if that limit is exceeded. This first adapter uses one working resolution and a local one-pass search, not a native multiresolution pyramid.
- **Internal direction:** fit anatomy as AFNI source to the seed-positioned EPI base, using an EPI signal-support weight. With `S` the manual moving-to-fixed RAS seed, `N` the translation that centers its EPI pivot, `C = diag(-1,-1,1,1)`, and AFNI's saved base-to-source DICOM matrix `M`, the forward candidate is `inverse(N) * C * M * C * N * S`. Convert only validated rigid matrices back to the viewer's pose representation. Tests verify translation, rotation, oblique anisotropic grids and nonzero pivots.
- **Support:** finite, nonzero signal masks with a configurable cutoff (default 2% of each original volume's 99th-percentile magnitude). These are independent of display ranges and are not brain masks. Reject degenerate intensity variation or insufficient support. Overlap is checked against original geometry: the default 50% threshold for eligible EPI signal is an advisory warning, never an absolute job rejection. An overlap drop greater than the default 2 percentage points is also advisory. Such candidates remain reviewable; both backends still require at least 64 paired signal voxels and valid costs. The absolute percentage is not an alignment-quality score; differing tissue contrasts and slab coverage can make a good visual alignment score below 50%.
- **Evaluation:** Evaluate current alignment leaves the pose alone. After refinement, evaluate seed and candidate together with identical staged volumes, masks, interpolation and all eligible matching points. Parse named cost columns, reject nonfinite outputs and out-of-bound/non-rigid results. An improved scalar score never automatically accepts the candidate.
- **Jobs:** one background worker, shared immutable CPU volumes, stage progress, cooperative cancellation, a killed/reaped AFNI child on cancellation, isolated temporary files and cleanup. Manual edits or dataset replacement invalidate/cancel the job. Closing alignment cancels and joins the worker. AFNI gets two OpenMP threads and a 30-minute process limit.
- **Review:** Before/After buttons above the four views and in the sidebar, plus the B shortcut, switch every view without changing the accepted pose. Comparison remains available after acceptance. Report center displacement (norm and R/A/S components), net rotation and maximum slab-corner displacement relative to the seed, alongside costs, overlap, time and backend logs. Accept creates one undo step; Reject preserves the seed; Close comparison preserves an accepted pose. Every export uses the accepted/manual transform regardless of comparison state. Accepted JSON exports include backend, settings, movement and diagnostic provenance.

### Phase 4B initial implementation — native afni-core costs

- Cargo.lock pins the published afni-core revision `45843592f5336f3198e14d691dcb147ef2869030`. No local Cargo override or afniru dependency is used.
- The built-in backend calls afni-core’s `registration_cost` kernels for all 11 metrics. Sumaru supplies physical local blocks, fixed histogram ranges, validity weights, deterministic sampling and the bounded optimizer.
- A cancellable six-parameter coordinate search starts at the manual seed, obeys translation/rotation bounds and uses the shared overlap safeguards. It samples up to 32,768 eligible working-grid points, stops at a 0.025 mm/degree step tolerance or approximately 480 evaluations, and rechecks overlap on original geometry.
- AFNI remains the default. Native refinement needs no AFNI executable; AFNI matrix export still needs `3dAttribute` for native geometry. Both use the same job/review/accept contract.
- This initial native implementation has one working resolution. It does not claim AFNI optimizer equivalence. Multiresolution search, supplied masks and broad slab benchmarking remain work.

Next: validate manually seeded real 7T EPI/T1 cases, tune support and resolution, and profile responsiveness. Session save/restore stays deferred.

### Comparison usability follow-up

The comparison bar now stays visible above the quadrants, with disabled controls and a reason when no candidate is available. Successful refinement opens After automatically. Before uses a cyan EPI overlay and After uses orange in both GPU slices/3D and native-resolution CPU slices. Color is part of the render cache key, so even an unchanged pose visibly switches state. The B/Shift+B shortcut now ignores ordinary button focus while respecting text editing; the previous keyboard-focus guard could suppress it after clicking a button. Export still uses only the accepted transform.

Focused checks: 24 alignment tests pass, including button-focus/Shift+B/text-entry regression coverage and native slice tint checks. The explicit Metal CPU/GPU conformance check passes for both colors, including color-only cache invalidation; both Before and After workspaces were rendered and inspected. These checks supplement the full regression checkpoint below.

### Evaluation history follow-up

Renamed the action to **Evaluate current alignment**. It measures the visible pose (including a Before/After preview) without changing the accepted transform or closing comparison. The **Evaluation history** section retains up to 128 successful evaluations/refinement trials, newest first, across manual edits and undo/redo. Every entry records backend/version, metric, settings, pose, cost, overlap and elapsed time. Evaluations compare against the previous evaluation with matching backend/version, metric, grid and signal/overlap settings; refinement trials compare their own paired scores. Changed settings start a baseline instead of comparing unrelated scores. Deltas report Better/Worse/Unchanged cost, with overlap visible and no automatic acceptance or alignment-quality claim.

History is in memory, resets on successful volume/frame replacement and does not implement session persistence. Cancelled, stale and failed jobs do not add scores. Focused checks: **26 alignment tests passed** including comparison grouping, bounded retention, edit/undo retention, stale-result exclusion, input reset and evaluation preserving Before/After state.

### Job visibility and completion follow-up

Evaluation/refinement now open an **Alignment progress / output** panel immediately. It retains elapsed time, stage, bounded live console, Cancel and Copy output controls, and an explicit Completed/Failed/Cancelled/Invalidated result. It stays open for immediate failures and can be reopened from above the quadrants. AFNI commands stream combined stdout/stderr while running; native jobs report stages, evaluation counts/current costs and the final stop reason. Failure details are retained even when temporary process files are cleaned up. The comparison bar reports failed/cancelled jobs instead of continuing to instruct the user to start refinement.

The worker launch/completion code is shared with integration tests. Successful native and AFNI jobs populate history and enable Before/After; cancellation, stale results and process failures cannot create a successful score. A scripted-process test verifies both stdout and stderr arrive before process exit and that failure output survives. With the supplied 7T frame 0 and header placement, actual evaluation/refinement completed through this worker-to-UI state path on both backends: AFNI approximately 2.5/2.7 s; native approximately 2.4/4.5 s (debug). Evaluations created history entries and refinements enabled After. This did not reproduce the user’s missing-result report from their manual pose; previously hidden early failures are now observable in the panel. These timings validate execution, not alignment quality. The actual AFNI-output panel was rendered and inspected for layout review. Full regression checks passed: 527 tests, 0 failures, 9 opt-in tests ignored; actual AFNI worker completion, real 7T worker completion and Metal panel rendering passed separately. Both debug and release binaries were rebuilt.

### Reported slab overlap blocker resolved

The captured log identified the actual blocker: at the user’s manual pose (RAS shift −0.601046, 0, +9.827414 mm; zero rotations), signal-mask overlap was 38.807%, below Sumaru’s previous 50% hard cutoff. AFNI had only run its `-help` capability probe; neither optimizer had started. Native jobs hit the same Sumaru rule. This supersedes the earlier unconfirmed missing-result diagnosis.

Absolute mask overlap is now advisory for **both evaluation and refinement**. The control is labeled **Warn below overlap** and displays percentages. Low-overlap evaluations and candidates remain clearly marked in results/history, but can proceed without changing the default warning level. Too few usable paired voxels and invalid costs remain rejection conditions. The overlap-loss rejection retained at this checkpoint is removed in the follow-up below. AFNI’s long capability help dump is suppressed while actual evaluation/optimization stdout/stderr remains live.

An opt-in regression test uses the exact reported pose and supplied frame 0 through the worker-to-UI completion path on both backends, verifies the advisory warning, scored history and refinement comparison, and checks the full help dump is absent: `alignment::app::job_tests::real_7t_reported_pose_continues_below_absolute_overlap_advisory` with `SUMARU_7T_FIXED` / `SUMARU_7T_MOVING` set. The exact-pose check passes for evaluation and refinement on both backends at the unchanged 50% advisory level: AFNI overlap 38.807% → 37.604%, native 38.807% → 38.021%, both within the former 2 percentage-point limit at that checkpoint. The 32 focused alignment tests passed at that checkpoint. This verifies execution and state handling; resulting anatomical alignment still requires slice/edge review.

### Overlap-loss review follow-up

The second supplied pose (RAS shift −0.431679, 0, +8.284522 mm) exposed the remaining rejection gate: both optimizers finished, but Sumaru discarded candidates after the original-resolution signal-mask overlap dropped more than 2 percentage points. This hid useful candidates and made a completed run appear to fail.

**Both absolute overlap and overlap loss are now advisory on both backends.** The native search no longer uses the overlap-loss warning level as a search constraint. Empty/insufficient paired support and invalid costs are still rejected, and rigid search bounds remain unchanged. The **Warn if overlap drops** control, live log, result and history identify significant losses. Warnings report three decimal places and keep the candidate available for Before/After review, explicit acceptance and undo. Changing warning levels does not break comparability between otherwise identical cost evaluations. Accepted-transform JSON records the thresholds as `overlap_warning_fraction` and `overlap_loss_warning_fraction`.

Focused regression coverage includes advisory precision, retained hard sample checks, unchanged-pose score comparability, synthetic recovery and the worker lifecycle (33 tests passed). The opt-in `alignment::app::job_tests::real_7t_overlap_loss_keeps_candidate_for_review` test uses the second reported pose and original input data through both backend workers; it checks candidate/history availability, warning reporting, acceptance and undo. Alignment quality still requires visual inspection.

### Clickable history comparison — 0.5.1

History headings now select the recorded evaluated/result pose; refinement entries additionally expose their pre-refinement pose. Selecting history captures the previously displayed transform as **Current snapshot**, preserving pending refinement review and the accepted working pose. Selecting additional records keeps that current snapshot fixed. All four views share the selected transform, with cyan for History and orange for Current; B toggles. Close history comparison restores the previous view without accepting/rejecting a refinement. Evaluation still measures the displayed pose.

**Restore selected history** explicitly makes the selected historical pose the working alignment as one undoable edit and clears a superseded candidate. Restore is disabled during jobs. Manual manipulation and starting refinement are disabled during history comparison; close comparison or restore first. Previewing never changes exported matrices. Input/frame replacement clears history comparison. The selected pose and current snapshot are copied, so pruning the 128-entry log cannot invalidate an active comparison.

Focused validation: 36 alignment tests passed, including actual history-row clicks and B input, a stable current snapshot across selections, pending-candidate preservation, export during preview, restore/undo/redo and input reset. The actual workspace can be rendered in this state with `SUMARU_PREVIEW_REFINEMENT=1 SUMARU_PREVIEW_HISTORY=1` and the existing ignored renderer test.

### Refinement validation checkpoint

Current checks: **527 regression tests passed, 0 failed, 9 ignored**. Separately, actual AFNI seeded refinement (all 11 metrics evaluated), actual oblique matrix application in `3dAllineate` and `3dWarp`, and a Metal render of the updated candidate-review workspace passed. Default ignored tests comprise two GPU checks, three AFNI checks, two opt-in real 7T checks and two other external-data checks. Clippy completed with existing repository warnings and none in `src/alignment/`.

AFNI integration checks recover a planted oblique, anisotropic slab misalignment using absolute correlation for same contrast and LPC for inverted contrast; transformed slab corners are within 0.8 mm of known truth. Native tests evaluate all 11 kernels and recover these contrast cases within 1 mm at slab corners. Export tests compare actual AFNI-resampled intensities against CPU samples from the original oblique geometry. State tests cover persistent comparison after acceptance, physical movement calculations, undo, stale results and export during preview.

The supplied `ds002076/sub-01` case was exercised with its 320×320×224 T1 (0.7 mm) and frame 0 of the 162×162×22 EPI (0.926×0.926×1.1 mm; 24.1° oblique). Frame extraction wrote only to `target/alignment-real/`; source data was untouched. Both backends completed LPC searches from header placement with ±2 mm/2° bounds: AFNI cost −0.006730 → −0.020767, overlap 53.75% → 54.09%, about 2.6 s; native cost 0.017602 → 0.001780, overlap 53.75% → 56.78%, about 4.4 s in this debug run. These are separate backend scales. Both candidates hit translation bounds, and this was **not the user’s manual seed or a validated final alignment**. This checks data/worker integration, not alignment quality or general performance. Reproduce with `SUMARU_7T_FIXED` and `SUMARU_7T_MOVING` paths and the ignored `alignment::refinement::tests::real_7t_refinement_smoke` test.

A local NMI search on the inverted synthetic fixture improved its cost but missed the known transform. This is a retained limitation of that tested configuration, not evidence that every exposed metric has the same capture range. LPC is the initial EPI/T1 choice; candidate review and held-out real-data validation remain necessary.

Reproduce AFNI conformance with `cargo test --offline --lib alignment::refinement::tests::afni_recovers_seeded_oblique_slab_and_inverted_contrast -- --ignored --nocapture`. Reproduce a rendered review of an actual AFNI result on the local anatomy/synthetic slab with `SUMARU_PREVIEW_REFINEMENT=1 cargo test --offline --lib alignment::app::preview_tests::render_alignment_workspace -- --ignored --nocapture` (requires AFNI and GPU access).

## Decision and scope

Use a dedicated `sumaru align` launch mode, analogous to `sumaru tc`, with its own initial layout, controls, shortcuts, and display defaults. Following user review, the default is **one native window**, with:

1. **Controls sidebar (left, resizable and scrollable)**: collapsible Volumes, Manual transform, Views, Appearance, Refinement and Export sections. Appearance starts collapsed; the others start open. Shared controls appear once, including optimization settings and candidate review.
2. **Alignment views (right)**: a 2×2 grid with coronal (upper left), sagittal (upper right), axial (lower left), and true 3D volume rendering (lower right), inspired by the supplied Freeview examples. All four views share one transform. They are new sumaru code, not a linked afniru application.

The former separate controller and window-reopen/layout actions have been removed. One window, GPU surface, egui context, and redraw lifecycle replaces the multi-window orchestration. The controller remains a UI component, so its controls stay organized without a separate native window.

Frame selection is shown only for sources with more than one volume. NIfTI and AFNI loaders retain the source frame count during the existing decode; the selector is bounded to `0..frame_count`. Opening or dropping a different dataset starts at frame zero, while explicit CLI frame arguments remain supported.

Clicking an already-active Translate EPI or Rotate EPI button returns to Navigate. In Translate EPI mode, a left drag in a flat slice moves EPI within that physical plane; it leaves the crosshair and slice position unchanged. In Navigate, the same gesture moves the shared crosshair. Right-drag pans a slice regardless of the active tool. Slice rotation is not implemented; Rotate EPI currently operates in the 3D quadrant or numeric fields. A RAS constraint perpendicular to a slice yields no movement in that slice.

**Naming:** the alpha overlay is now labeled **Transparency**, with an **EPI opacity** slider. Checkerboard remains the distinct alternating-tile comparison, and Edges remains separate; those modes do not use the opacity slider.

Manual placement seeds a bounded registration refinement. A candidate is explicitly accepted before it becomes the working transform. Preserve original voxel data and geometry. Refinement may resample temporary working copies; any final output resampling must use the complete transform and original data.

The original three-window concept in `docs/mockups/alignment-mode.html` is historical and has been superseded by the single-window sidebar/four-view layout. The actual implementation preview is generated at `target/alignment-preview/workspace.png`; it uses local anatomy and a synthetic slab, not registered EPI.

## Implementation checkpoint — manual workspace

The first implementation lives entirely in sumaru's `src/alignment/` (`app.rs`, `ui.rs`, `session.rs`, `gpu.rs`, `volume.wgsl`, and now `refinement.rs`). Afniru was used as a behavior/design reference; there is **no source-path dependency, runtime link or application embedding**. The coordinate-aware viewers are new sumaru code. The viewer uses the existing GUI dependencies; native costs now use the published afni-core revision pinned above.

Implemented:

- `sumaru align`, with optional `--fixed`, `--moving`, `--fixed-frame` and `--moving-frame` (zero-based, default 0).
- One native window with a resizable controls sidebar and four volume/slice quadrants, alignment-specific defaults, and no duplicated toolbar controls.
- Asynchronous volume decoding and display-copy preparation, explicit drop roles when replacing loaded data, and stale-load protection.
- Joint front-to-back ray casting of the two datasets with separate visibility, opacity, intensity ranges and background cutoffs; moving bounding box and RAS axis guides.
- Navigate / Translate / Rotate tools with click-again-to-deactivate behavior, optional RAS axis constraints, six numeric transform fields, and undo/redo/reset. Translation works in the 3D view and each flat slice plane; Rotate EPI shows independently draggable R/A/S rings and grab handles in 3D, including before any refinement. Rings rotate about fixed world axes through the transformed EPI center; nearly edge-on rings and background drags use horizontal motion (background defaults to S or the selected axis). A whole drag produces one undo step. Translation arrows remain visual guides. Return to manual editing exits comparison without accepting a candidate.
- Linked axial/sagittal/coronal views with radiological labels, crosshair, slice scrolling, pan/zoom, Transparency/Edges/Checkerboard displays. GPU reslicing uses native data when it fits the 256-voxel display limit; larger inputs use the full-resolution CPU sampler for the visible 2D plane. The 3D preview alone is downsampled. Render results are cached until their inputs change.
- Forward moving-to-fixed RAS transform export with source geometry and frame provenance in JSON; original files remain unchanged.
- Correct explicit NIfTI/AFNI frame selection and source counts; frame controls hidden for single-volume sources; invalid-sample preservation for alignment, invalid-affine rejection, and compressed AFNI mixed-type frame tests.

Current scope: AFNI refinement is available when `3dAllineate` is installed; initial native refinement is built in. JSON and both AFNI matrix formats are available. Session restoration/layout persistence, resampled output, crop controls, supplied masks, lighting/transfer-function editor and draggable translation handles remain unimplemented. NIfTI loading currently decodes the dataset in memory; prefer a prepared 3D EPI reference for large time series. CPU reslicing of large volumes and 3D interaction need profiling on representative 7T data before claiming the performance targets below.

Architecture adjustment: use the existing CLI subcommand enum to dispatch into the isolated alignment application, rather than adding more mode flags or refactoring the large surface viewer. It uses sumaru's existing winit/egui/wgpu dependencies and leaves `tc` and surface window lifecycle intact. Numerical sampling stays in this module for now; extraction to afni-core can happen with the registration API.

Validation includes geometry/undo/frame tests, explicit Metal CPU/GPU conformance checks on oblique transformed volumes, and an offscreen render of the actual egui workspace using the local anatomy fixture plus a **synthetic cropped slab**. That preview is not a real EPI-registration validation. Reproduce it with `cargo test --lib alignment::app::preview_tests::render_alignment_workspace -- --ignored --nocapture`; images go to `target/alignment-preview/`.

Slice translation regression fix (2026-12-02): picking a rotation ring now selects an axis for that gesture only; it no longer changes the sidebar constraint used by translation. An interaction regression test reproduces the previous failure and covers each of the three rings followed by translation in all three slice planes, with camera/crosshair isolation and single-gesture undo. Explicit sidebar axis constraints remain supported.

Rotation interaction update (2026-12-02): **39 alignment tests passed, 0 failed, 9 opt-in tests skipped**. New tests drive real egui ring drags on each axis before any refinement, check unchanged camera and EPI center, and verify one-step undo/redo. Geometry tests verify rotations from a nonzero pivot and existing pose. Comparison-to-manual transition preserves the working pose and pending candidate. The actual Metal workspace renderer also passed and its manual-only rotation view was visually inspected. Reproduce with `SUMARU_PREVIEW_ROTATE=1 cargo test --offline --lib alignment::app::preview_tests::render_alignment_workspace -- --ignored --nocapture`.

Previous manual-workspace baseline (2026-12-02): **508 regression tests passed, 0 failed, 4 ignored** via `cargo test --offline --all-targets`. The ignored tests comprise two opt-in GPU checks and two external-data checks. Interaction tests cover all three slice-plane drag directions, single-gesture undo/redo, navigation after toggling off, pan isolation, axis constraints, and four-view target ordering, and frame-control visibility after dataset replacement. Loader fixtures exercise multi-volume, 3D and singleton-time NIfTI inputs and single/multi-brick AFNI inputs. The combined workspace was rendered with Metal and visually inspected; the earlier explicit CPU/GPU conformance check also passed. `cargo check --offline --all-targets`, the debug binary build, formatting, and diff checks passed. Clippy completed with existing repository warnings and no warnings in `src/alignment/`. The original native three-window launch was verified before this revision; real 7T interaction, the single native window lifecycle, and monitor testing remain open gates.

## Baseline inspected before implementation

Inspected local revisions: sumaru `e6b0300`, afniru `1bdfe5f`, afni-core `0dfd694`. Sumaru's Cargo.lock resolves afni-core to that same revision. These findings describe the inspected code, not all future versions.

| Area | Existing code | Reuse and missing work |
| --- | --- | --- |
| Launch mode | `src/main.rs` (`Commands::Tc`), `src/viewer/mod.rs` (`initialize_timecourse_mode` integration) | Follow the mode-specific startup pattern; add an explicit mode enum rather than mutually inconsistent boolean flags. |
| Volume loading | `src/volume.rs`, `src/surface.rs::VolumeSpace` | Dense scalar data and voxel/world geometry for NIfTI and AFNI. Add explicit frame selection, validity, and two-volume ownership. |
| GPU slices | `src/viewer/volume_view.rs`, `volume_slice.wgsl` | R32Float 3D texture, world-coordinate sampling, plane picking, opacity, world bounds. Currently one `Option<VolumeView>` and nearest sampling; no true volume ray marcher. |
| Native windows | `src/viewer/mod.rs`, `input.rs`, `ui.rs`, `gpu.rs` | Existing ROI/InstaCorr/mask windows and `WindowPane` plumbing. Add slice/controller panes, lifecycle, redraw scheduling, focus and DPI handling. |
| AFNI-like slices | `../afniru/src/render/slice.rs`, `geom/orient.rs`, `ui/view_area.rs`, `ui/view_state.rs` | Useful orientation, pixel aspect, interaction, crosshair and caching patterns. Integer-grid extraction is not a general oblique reslicer. |
| Overlay resampling | `../afniru/src/render/resample.rs` | Correct destination-to-source affine pattern and out-of-volume validity. Currently nearest-neighbor, full-grid resampling; unsuitable to repeat on every drag. |
| Affine math | `../afni-core/src/affine.rs` | Validated f64 transforms, inversion, composition, RAS/AFNI conversion. Reuse directly. |
| Registration | `../afni-core/src/lib.rs`, `correlation.rs` | Scalar correlations exist; no image registration optimizer, image pyramid, MI/NMI or local LPC registration engine found. This is new work. |
| Transform I/O | `../afni-io/src/aff12.rs` | Aff12 reading/writing exists in the sibling checkout and the module is present at sumaru's pinned afni-io revision. Verify its exact API when integrating. A file's numbers alone do not encode transform direction. |

Resolved baseline loader defect: NIfTI loading previously overwrote earlier frames while iterating 4D data. Alignment now explicitly selects and tests the requested NIfTI frame or AFNI sub-brick. Use a representative 3D EPI (selected frame or externally prepared mean); motion-corrected mean generation remains a separate workflow.

## Default launch and workflow

Implemented manual launch:

```sh
sumaru align
sumaru align --fixed anat.nii.gz --moving epi_reference.nii.gz
sumaru align --fixed anat.nii.gz --moving epi.nii.gz --moving-frame 3
```

- Empty launch opens the sidebar and four-view workspace in one window. Open buttons under Fixed anatomy/Moving EPI choose explicit roles; dropping fills fixed then moving when empty, and asks for a role when replacing loaded data.
- Populated launch starts with header geometry, fixed anatomy locked, moving EPI selected, rigid 6-DOF controls, navigation tool active, and no automatic optimization or center-of-mass shift.
- Fit the 3D camera to both bounds initially; provide Focus anatomy and Focus EPI when header positions are far apart. Camera fitting changes only the view.
- Default 3D presentation: neutral translucent anatomy, colored EPI, visible slab footprint, independent opacity/intensity transfer functions. Both are actual ray-cast volumes. Optional crop/clip planes expose internal structures; optional existing slice planes aid orientation.
- Default slice presentation: neutral anatomical underlay, moving EPI tint at moderate opacity, linked crosshair, orientation labels, millimeter readout, radiological convention explicitly indicated. Start crosshair at the EPI center mapped into fixed space; offer anatomy center when outside anatomy.
- The window starts maximized, with a resizable controls sidebar on the left and all four views on the right. The sidebar scrolls on smaller displays. Closing the window exits alignment mode. Broader monitor/work-area/DPI testing is pending.
- Alignment has independent startup defaults and does not inherit surface/ROI panels. Saved sidebar/window preferences and session restoration are pending.
- Workflow: load → rough 3D placement → inspect/fine-tune in three slices → refine from current placement → compare manual/candidate → accept or reject → export transform and optional resampled volume.

## Slice-view feasibility

**Moderate engineering effort, with high correctness sensitivity.** Opening another window is straightforward. The work is making both images agree at every pixel under arbitrary rotations, oblique acquisitions, anisotropic spacing, and different voxel grids.

The implemented workspace contains three flat slice viewports and a fourth 3D viewport in one native window. Axial, sagittal and coronal planes share one crosshair in fixed RAS millimeters. Scroll advances along a plane normal; clicking changes the shared crosshair; zoom and pan do not change the transform. All views respond to the same transform revision.

Use fixed-world orthogonal planes initially. Oblique native acquisition views can follow later; an oblique input must already sample correctly in the initial orthogonal views. Adapt afniru's interaction/orientation logic without importing its full eframe application. Both projects use egui 0.36.2, but afniru's eframe shell differs from sumaru's winit/wgpu event loop.

Prototype a CPU trilinear reslicer as a reference implementation and fallback, then sample the two existing GPU textures directly for interactive display. Avoid resampling an entire anatomical grid per pointer event. At drag time use reduced display resolution if necessary; refine immediately on release. Explicitly implement portable trilinear sampling for unfilterable R32Float, or validate an alternative supported texture format without sacrificing scientific scalar precision. Keep labels/masks nearest-neighbor.

Reuse mathematical sampling in afni-core; keep egui and GPU view code outside that numerical crate. Defer a shared GUI crate until both applications actually need the same stable abstraction.

## True 3D volume rendering

**Core implementation delivered in Phase 3; polish and validation remain.** The alignment shader now integrates both volume densities along a common ray. The pre-existing ordinary viewer slice shader remains separate.

- Add a ray-marching pass with independent per-volume world-to-voxel matrices, validity bounds, intensity-to-color/opacity transfer functions, step-size-corrected opacity, and front-to-back compositing with early termination.
- March both datasets in a common physical ray order. Rendering two independent transparent boxes and alpha-blending the final images gives misleading overlap/depth; use a joint sampling/compositing strategy and document the overlap rule.
- Transform moving bounds and sampling with exactly the same matrix used in slices and export. Keep scene/camera normalization out of the scientific transform.
- Add coarse preview resolution and larger steps while dragging, full quality on release, texture allocation limits, and downsampled GPU display copies when needed. Retain full-resolution CPU data for computation/export. Do not duplicate textures for each window.
- Expose anatomy/EPI opacity, robust intensity range, background suppression, and clipping. Skull can occlude the brain; allow supplied brain masks and transparent tissue presets, without claiming that a threshold is skull stripping.
- Use a slab bounding box and explicit translate/rotate gizmo for selection. Picking a semi-transparent voxel is ambiguous; volume picking is not a reliable pivot definition. Default pivot: moving volume center in world coordinates; allow crosshair pivot.
- Separate camera orbit from volume manipulation with visible Navigate / Translate EPI / Rotate EPI tools. Axis-constrained handles plus numeric fields provide reproducible changes. Each drag is one undo transaction.
- Test depth integration with existing surfaces/slice planes if they are visible. Start alignment mode with these optional layers off.

Acceptance: two genuinely ray-cast volumes can be inspected and moved at useful interactive rates; the same transform updates all three flat slices. Existing slice planes alone do not satisfy this milestone.

## Coordinate and state contract

Use immutable source data and original voxel-to-world matrices. Store authoritative transforms as f64, explicit RAS millimeters, column-vector algebra. Convert to glam/GPU f32 column-major layout only at the rendering boundary.

Let `A_f` and `A_m` map fixed and moving voxel centers to their native RAS worlds. Let `T` map moving world to fixed world. For a displayed point `x_f` in fixed world:

```text
fixed sample:   v_f = inverse(A_f) * x_f
moving sample:  v_m = inverse(A_m) * inverse(T) * x_f
output voxel:  v_m = inverse(A_m) * inverse(T) * A_out * v_out
```

Identity `T` means use header placement. Keep camera normalization separate. For a refinement delta expressed in fixed world, `T_candidate = delta * T_seed`. Define rotation about a recorded fixed-world pivot and document rotation order; do not reconstruct authoritative transforms from repeatedly rounded UI Euler angles.

Proposed `AlignmentSession` owns:

- Fixed/moving IDs, original geometry, frame selection, immutable data references, masks and provenance.
- Current manual/accepted transform, undo history, crosshair, pivot, display settings and monotonically increasing revision.
- Registration settings and a frozen job snapshot: input identities, seed, masks, bounds, metric, version and revision.
- Candidate transform and diagnostics separate from the accepted transform. Manual edits after a job starts invalidate automatic candidate application; cancel or retain it as a clearly stale result.

Commands from the sidebar and views update this state; viewports never own separate transforms. Preserve NaN/nonfinite validity separately from intensity zero. Outside the EPI field of view is transparent/no sample, not a black tissue value.

## Registration design

Default model: rigid six degrees of freedom. Affine scale/shear is advanced and follows evidence that it helps the target datasets. Susceptibility distortion, signal dropout, and within-run motion are not solved by rigid alignment; no promise of a perfect fit. Nonlinear correction and per-frame motion correction are out of initial scope.

Use a `RegistrationBackend` interface so the UI, geometry and review workflow do not depend on a particular optimizer.

| Backend | Purpose | Scope |
| --- | --- | --- |
| Native afni-core | Built-in cost kernels with an initial sumaru optimizer | 11 metrics, physical blocks, bounded cancellable coordinate search and overlap checks; pyramid and broader validation remain. |
| Optional AFNI executable adapter | Earlier reference-quality refinement and comparison | Explicit capability/version discovery, isolated job outputs, structured process arguments, cancellation and logs. Never silently substitute for native support. |

Both paths are implemented and share the seed/review contract; AFNI remains the default. Neither backend depends on session serialization.

Cost choices must reflect actual backend capabilities:

- Native kernels now cover all exposed metrics. Same-contrast correlation and inverted-contrast LPC have planted-transform tests; the remaining metrics have evaluation checks but need representative recovery benchmarks.
- LPC/LPA need local neighborhoods, valid support, weighting, and contrast-aware validation. Implementing scalar Pearson is not implementing LPC. Port and test deliberately.
- LPC+ZZ is a staged hybrid strategy, not just another scalar formula or a label for local correlation. Expose it only where implemented with verified behavior.
- AFNI documents LPC+ZZ for EPI/T1 alignment. Use that as a candidate AFNI preset and compare against alternatives on representative slab data; do not assume one preset always wins. [3dAllineate reference](https://afni.nimh.nih.gov/pub/dist/doc/program_help/3dAllineate.html)

Partial-coverage requirements:

1. Preserve the manual seed. No unconditional center matching; AFNI itself offers partial-coverage handling and a large-move strategy that omits center-of-mass shifting. [align_epi_anat.py reference](https://afni.nimh.nih.gov/pub/dist/doc/program_help/align_epi_anat.py.html)
2. Sample within valid moving support and user/supplied masks; allow a fixed anatomical ROI. Track valid overlap relative to the eligible moving mask, not the whole-brain bounding box.
3. Require minimum valid support and reject degenerate variance or empty overlap. Penalize or reject overlap collapse so leaving most of the brain cannot improve a score spuriously. Validate thresholds using data rather than baking in an unexplained universal percentage.
4. Use multiresolution sampling with physical smoothing scales; do not downsample a thin slab until it loses its anatomical information. Enforce a minimum through-plane sample count. Single-slice inputs need a separate model and are not an initial registration target.
5. Bounded local search around the seed, with editable translation/rotation bounds and optional locked axes. Never allow a local pass to silently become unrestricted global search.
6. Report metric name/direction, valid support, stop reason, transform change and time. Compare seed and candidate on identical evaluation settings; raw values across different metrics or pyramid levels are not comparable quality scores.
7. No automatic acceptance from a cost improvement alone. Blends, edges, checkerboards and before/after slices remain available during review.

The implemented AFNI jobs run off the UI thread with immutable inputs, progress events, cooperative cancellation and stale-result protection. All threads/processes release resources on failure or shutdown.

## Export delivered early; session persistence — Phase 5, deferred

JSON transform export and both requested AFNI formats are implemented. Session save/restore remains deferred. Keep job snapshots, seed/candidate transforms and diagnostics in memory during Phase 4; saved sessions are not a prerequisite for refinement.

Separate **Accept transform** (session state), **Save transform** (matrix + metadata), and **Export resampled volume** (new data on an explicitly chosen grid).

- Save a versioned session with paths/identities, selected frames, original affines, forward RAS `T`, seed, pivot, settings, backend/version, diagnostics, masks and output choices. Restore checks changed/missing inputs.
- Implemented: JSON forward RAS transform and provenance; one-row `.aff12.1D` for `3dAllineate -1Dmatrix_apply`; three-row `.1D` for `align_epi_anat.py -pre_matrix` (or `afni_proc.py -align_opts_aea -pre_matrix`). The latter initializes anatomy-to-EPI and replaces AEA’s built-in obliquity initialization. See the README for commands.
- For original oblique data, simple RAS sign flips are insufficient for AFNI’s plumb-coordinate application. Read `IJK_TO_DICOM` as `P_f` / `P_m` and validate `IJK_TO_DICOM_REAL` against loaded geometry using `3dAttribute`. With original RAS affines `A_f` / `A_m` and forward moving-to-fixed `T`, export `M = P_m * inverse(A_m) * inverse(T) * A_f * inverse(P_f)`. This is fixed-plumb to moving-plumb: AFNI’s base-to-source pull matrix, also the anatomy-to-EPI forward pre-matrix. Only for cardinal inputs does it reduce to `C * inverse(T) * C`, with `C = diag(-1,-1,1,1)`.
- Both exports always use the accepted/manual transform, not the current comparison view. Point mappings and actual oblique `3dAllineate` / AEA-style `3dWarp -matvec_in2out` application are tested. [Matrix direction documentation](https://afni.nimh.nih.gov/pub/dist/doc/program_help/3dAllineate.html), [AEA pre-matrix documentation](https://afni.nimh.nih.gov/pub/dist/doc/program_help/align_epi_anat.py.html).
- The AFNI adapter must verify initialization semantics independently; `-1Dmatrix_apply` applies a transform and is not a refinement initializer. The implemented adapter uses explicit cardinal working grids and tested matrix composition as described above.
- Resample once from original data with the complete transform. Default output grid may be fixed anatomy, but show dimensions, voxel size and interpolation; permit native-resolution alternatives. Labels use nearest-neighbor. Write coherent qform/sform and provenance without modifying input headers.
- Exporting the reference transform does not motion-correct a 4D run. Applying it to other frames requires compatible geometry and an explicit workflow.

## Work packages and gates

Estimates are planning ranges for one engineer familiar with Rust/wgpu, not measured benchmarks or delivery commitments. They include focused tests and review but exclude new research datasets and nonlinear registration.

| Phase | Work | Estimate | Exit gate |
| --- | --- | --- | --- |
| 0 | Geometry/loader audit, representative slab fixtures, AFNI conventions and GPU feasibility spike | 3–5 days | Frame selection and point-mapping tests pass; memory/render strategy documented. |
| 1 | `align` CLI, session/command model, two-volume loading, native workspace and defaults | 3–5 days | Empty/populated launch opens one window with four views and controls; existing modes unaffected. |
| 2 | Flat linked reslices, blend/edges/checkerboard, crosshair/pan/zoom, CPU reference and GPU preview | 5–8 days | Oblique unequal grids agree physically; all three planes follow one transform. |
| 3 | Joint 3D ray casting, transfer functions, slab bounds, gizmos, manual 6-DOF and undo | 7–12 days | Both rendered volumes can be moved; linked slices agree; interaction profiled. |
| 4A | Optional AFNI adapter with supported cost functions, seeded rigid refinement, cancel/review/accept | 4–7 days | Known-transform and real-slab comparisons pass; unsupported options cannot be selected. |
| 4B | Native afni-core pyramid, validity-aware metrics, rigid optimizer and diagnostics | 15–25 days | Seed recovery and multimodal slab benchmark gates met; no AFNI parity claim without comparison. |
| 5 | Deferred session save/restore and layout persistence, transform export, explicit output-grid resampling | 3–5 days | Reload and exported point/voxel mappings round-trip; originals unchanged. |
| 6 | Integrated dataset validation, performance tuning, window/input edge cases and documentation | 5–8 days | Held-out slab QC reviewed; regression and export checks pass. |

These are original full-scope planning ranges, not estimates of remaining work after the manual MVP. Phase 4 now precedes Phase 5; its adapter/native estimates are alternative work packages unless both are deliberately selected. Re-estimate the next milestone after the capability/metric task, particularly for thin-slab metrics and any native LPC+ZZ work. Session persistence is explicitly excluded from the next milestone.
### Implementation checklist

- [x] Phase 0: fix explicit NIfTI/AFNI frame selection; validate geometry and preserve invalid-sample support.
- [x] Phase 0: add synthetic loader and oblique transform fixtures.
- [ ] Phase 0: collect representative real slab fixtures and record memory/performance baselines.
- [x] Phase 1: add `AlignArgs` and an explicit CLI alignment dispatch; isolate the application instead of refactoring the surface/timecourse viewer.
- [x] Phase 1: create the sumaru-owned session, unified four-view window and embedded controls sidebar; preserve existing viewer modes.
- [x] Phase 2: implement shared CPU/GPU reslicing and physically correct plane labels/aspect in `src/alignment/`; extraction to afni-core is deferred until the registration API stabilizes.
- [x] Phase 2: linked crosshair, zoom/pan/scroll, Transparency/Edges/Checkerboard, and EPI dragging in all slice planes.
- [ ] Phase 2: validate fine adjustment on real 7T EPI and profile native-resolution CPU fallback.
- [x] Phase 3: shared alignment textures and joint volume ray casting in `gpu.rs` / `volume.wgsl`, independent appearance and immutable source data.
- [x] Phase 3: rigid manual positioning, toggleable manipulation modes, constraints, numeric controls and undo/redo.
- [x] Phase 3: visible R/A/S rotation rings with draggable handles, world-axis rotation about the EPI center and single-gesture undo; available on fresh manual-only sessions.
- [ ] Phase 3: draggable translation handles, clipping/masks, richer rendering and target-hardware responsiveness measurements.
- [x] Phase 4: AFNI capability checks and cost evaluation at the manual seed, with metric direction and valid-support diagnostics.
- [x] Phase 4A: AFNI discovery, explicit cardinal working grids, correct seed/result composition and actual seeded-refinement conformance fixtures.
- [x] Phase 4B (initial): integrate published afni-core `registration_cost` kernels, all 11 costs, physical local blocks and bounded cancellable coordinate search.
- [ ] Phase 4B: multiresolution search, supplied masks and broader native recovery/performance benchmarks.
- [x] Phase 4: bounded rigid optimization and controller worker/result lifecycle; progress, cancel, stale-result protection, preview, reject, accept and undo.
- [x] Phase 4: synthetic planted-transform recovery, overlap safeguards, cancellation and review/export state checks.
- [x] Phase 4: Before/After comparison before and after acceptance; B shortcut; center/net-rotation/corner movement summaries; collapsible sections with Appearance closed by default.
- [x] Phase 4: evaluate the displayed pose without moving it; retain comparable cost/overlap history across manual edits and record refinement trial deltas.
- [x] Phase 4: supplied real 7T frame integration smoke check on both backends (not an alignment-quality gate).
- [ ] Phase 4: representative real slab EPI comparisons, supplied masks and performance/metric validation.
- [x] Phase 5 (partial, already available): export forward RAS JSON transform with input/frame provenance.
- [ ] Phase 5 (deferred): save/restore versioned alignment sessions and sidebar/window layout.
- [x] Phase 5 (brought forward): native-obliquity-aware AFNI application and AEA pre-matrix exports, with actual AFNI voxel-mapping tests.
- [ ] Phase 5 (deferred): single-pass resampled-volume output.
- [x] Phase 6 (partial): user-facing launch/gesture documentation, geometry/frame/interaction regression tests and actual UI render previews.
- [ ] Phase 6: reproducible performance benchmarks, held-out real EPI QC and monitor/input release checks.

## Validation and performance gates

- Geometry: identity, translations, rotations about non-origin pivots, inverse/composition, RAS/DICOM conversion, anisotropic spacing, oblique affines, permuted/flipped axes, left/right asymmetric phantoms, and voxel-center/texture-half-voxel agreement.
- Data: first/selected 4D frame, AFNI scaling, NIfTI qform/sform precedence, NaN validity, different dimensions, missing headers, singular transforms and zero-volume overlap.
- Rendering: compare CPU/GPU sampled intensities away from boundary ambiguities, known edge support, anatomical orientation labels, tri-planar crosshair agreement, transformed volume bounds and transparency ordering. Inspect real outputs, not just synthetic pictures.
- Interaction: drag/rotate affects moving data only; navigation affects camera only; undo is one gesture; numeric and mouse changes agree. Resize the window/sidebar, minimize/restore, multiple displays/DPI and lost pointer capture preserve state.
- Registration: recover planted rigid transforms on full and cropped/oblique synthetic data; test low contrast, thin slabs, poor overlap and perturbations around the seed. Use held-out real 7T cases and independent landmark/edge review; report failure rates as well as cost changes.
- Concurrency: cancel at each stage, failed/missing external backend, manual edit during job, dataset replacement, stale completion, window close and application shutdown.
- Export: transform round-trip, known point mappings, actual AFNI matrix application and resampled-image comparisons, source preservation and session reload with missing/changed inputs.
- Target, to measure on named hardware: interactive 3D + slices at about 30 fps during drag, input-to-preview under 100 ms, final-quality redraw under 250 ms after release for representative data. Optimize only after recording dimensions, GPU, memory, quality and timing; do not promise those rates on every 7T dataset.
- Memory: account for original CPU samples, two GPU textures, masks, pyramids and output buffers. A 512³ f32 volume alone is 512 MiB. Share immutable data/textures, cap caches and choose display downsampling before allocation failure.

## Current implementation and next increment

The working increment includes the launch path, three flat views, genuine dual-volume rendering and manual placement. Cost evaluation and bounded refinement through AFNI and native afni-core, persistent Before/After review, movement reports and AFNI exports are now implemented. Next validate manually seeded real slab EPI behavior and performance; the initial real-data smoke check does not close that gate. Session save/restore and layout persistence come later. Remaining viewer polish and release checks stay tracked without blocking refinement unless they expose a correctness or usability issue in that workflow.

AFNI integration references: [3dAllineate options and matrix conventions](https://afni.nimh.nih.gov/pub/dist/doc/program_help/3dAllineate.html), [AFNI maintainers on oblique affine handling](https://github.com/afni/afni/issues/116).
