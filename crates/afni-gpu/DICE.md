# Anatomical overlap after nonlinear registration

One participant, two 1 mm targets and 87 regions. Each score compares
a native FreeSurfer `aparc+aseg` region carried into the target with a
separately defined target region. None of the registration objectives
used these labels. The [registration experiment](QWARP_DIAGNOSTICS.md#full-resolution-comparison)
describes the input images, optimizer settings and timings.

## Results

Each cell is the arithmetic mean of the per-region Dice coefficients.
Every method uses the same regions, including the same left/right split.
The two right columns use a second set of reference segmentations.

| Registration | MNI152, AFNI FS | Colin27, AFNI FS | MNI152, SynthSeg | Colin27, SynthSeg |
|---|---:|---:|---:|---:|
| Affine only | 0.5063 | 0.4463 | 0.5367 | 0.4812 |
| C 3dQwarp | 0.6065 | 0.5425 | 0.6461 | 0.5870 |
| Rust GPU, independent | 0.6082 | 0.5416 | 0.6460 | 0.5850 |
| Rust GPU, AFNI level-2 restart | 0.6067 | 0.5419 | 0.6452 | 0.5860 |
| Rust GPU, restart with Powell throughout | 0.6070 | 0.5439 | 0.6463 | 0.5869 |
| ANTs SyNOnly | **0.6382** | **0.5581** | **0.6776** | **0.6142** |

The independent and restart GPU fits use dense scoring, Powell through
level 3 and batched diagonal updates afterward. The last GPU row keeps
Powell for every remaining patch. Starting at AFNI's level-2 field
improved field agreement with C but gave no consistent gain in mean Dice.
The mean absolute **regional** difference between independent Rust and C
was 0.0089 on MNI152 and 0.0075 on Colin27 with the AFNI references.
The small differences in the overall means conceal larger regional changes.

| AFNI reference | Regions | Affine | C | Rust independent | SyN |
|---|---:|---:|---:|---:|---:|
| MNI152 cerebral cortex | 68 | 0.4351 | 0.5654 | 0.5664 | 0.5946 |
| MNI152 other structures | 19 | 0.7613 | 0.7537 | 0.7579 | 0.7944 |
| Colin27 cerebral cortex | 68 | 0.3703 | 0.4844 | 0.4830 | 0.4992 |
| Colin27 other structures | 19 | 0.7181 | 0.7503 | 0.7516 | 0.7689 |

### Where to inspect

* SyN exceeded C in 62 of 87 regions on MNI152 and 56 on Colin27.
  With SynthSeg targets the counts were 64 and 63. SyN also exceeded
  independent Rust in 62 and 61 regions with the AFNI atlases.
* On MNI152 the left paracentral parcel scored 0.4333 for C and
  0.5129 for Rust. On Colin27 the left precentral parcel scored
  0.3772 for C and 0.3379 for Rust. Both differences retained their
  direction when switching to SynthSeg.
* The right putamen lost overlap relative to affine alone for both
  C and Rust on both targets with both references. For example, MNI152
  AFNI scores were 0.8278 after affine, 0.7394 for C and 0.7367 for Rust.
  This region is worth inspecting for local displacement and boundary changes.
* Reference choice matters. MNI152 right accumbens scores for C and
  SyN were 0.5122 and 0.5519 with the AFNI atlas, versus 0.7842 and
  0.8223 with SynthSeg. Small structures are particularly sensitive to
  label boundaries. These labels are automated estimates. One participant
  and correlated regional observations cannot establish population accuracy.

## How the labels were compared

1. Use the original FreeSurfer IDs in `SUMA/aparc+aseg.nii.gz`. The
   AFNI `afni_fs_aparc+aseg_2000.txt` mapping reproduced the native
   `aparc+aseg_REN_all` volume voxel for voxel. Convert AFNI's target
   REN values back to FreeSurfer IDs before matching. The two AFNI atlases
   contain the same 87 nonzero labels. The other 19 labels
   cover bilateral cerebellar cortex, thalamus, caudate, putamen,
   pallidum, hippocampus, amygdala, accumbens, ventral diencephalon
   and the brainstem.
2. Compose the residual DICOM pull with the shared affine pull, then sample
   the original labels **once** using nearest neighbor. The affine baseline
   uses the same matrix. The SyN run's extra affine was verified as identity.
3. `FS.afni.MNI2009c_asym` matches MNI152 directly. `FS.afni.TTN27`
   lives in Talairach space. For the `MNI_caez_N27` target, transform each
   MNI voxel center with AFNI `Vecwarp -forward` and the 12-piece warp
   from `TT_N27+tlrc.HEAD`, then sample the atlas with nearest neighbor.
   Replaying TT_N27 intensities with linear interpolation gave Pearson
   r = 0.99567 within the positive Colin27 template. The atlas transfer
   adds uncertainty to that comparison.
4. Run FreeSurfer 8.2.0 SynthSeg 2.0 with cortical parcellation on each
   actual template independently. Keep the same 87 regions. This control
   avoids transferring any Talairach labels.
5. Dice is twice the voxel intersection divided by the sum of both region
   sizes. Count across the entire template grid so predictions outside the
   target region count against the score. Exclude background as a scored
   class. A missing prediction for an existing reference region scores zero.

The affine replay of the original masked brain correlated above 0.999999
with both saved input images. Independent double-precision composition
and nearest-neighbor sampling differed from AFNI at 2–10 voxels per
volume across the 12 pulls, all within 0.000014 voxel of half-grid
rounding boundaries. The reported scores use AFNI sampling throughout.
Eighteen spot checks with `3ddot -dodice` matched to printed precision.

## Reproduce

Use a fresh private directory for each template. The example assumes
absolute paths, an already fitted residual warp for each method and a
shared affine transform. A combined warp that already includes the affine
must be applied directly. Dependencies are AFNI, NumPy, NiBabel and SciPy.
The optional second reference also requires FreeSurfer with SynthSeg.

```bash
umask 077
native="$SUMA/aparc+aseg.nii.gz"
lut="$HOME/abin/afni_fs_aparc+aseg_2000.txt"
3dAllineate -master "$base" -base "$base" -source "$native" \
    -1Dmatrix_apply "$affine" -final NN -prefix "$out/affine.nii"
for method in afni rust restart powell syn; do
    # Save each residual as $warps/METHOD.nii before running this loop.
    3dNwarpApply -master "$base" -source "$native" \
        -nwarp "$warps/$method.nii $affine" -interp linear -ainterp NN \
        -prefix "$out/$method.nii"
done
mri_synthseg --i "$base" --o "$out/synth.nii.gz" --parc --keepgeom \
    --cpu --threads 5 --noaddctab
atlas="$HOME/abin/FS.afni.MNI2009c_asym.nii.gz"
extra=()
if [[ "$template" == Colin27 ]]; then
    atlas="$HOME/abin/FS.afni.TTN27.nii.gz"
    extra=(--tt-n27 "$HOME/abin/TT_N27+tlrc.HEAD")
fi
python3 crates/afni-gpu/tools/compare_dice.py "$base" "$lut" "$atlas" \
    "$out/scores.csv" "${extra[@]}" --synthseg "$out/synth.nii.gz" \
    --labels Affine "$out/affine.nii" --labels AFNI "$out/afni.nii" \
    --labels Rust "$out/rust.nii" --labels Restart "$out/restart.nii" \
    --labels Powell "$out/powell.nii" --labels SyN "$out/syn.nii"
```

The CSV includes the region name, FreeSurfer ID, AFNI REN ID, both voxel
counts, intersection and Dice for every method and reference. Keep these
files and the warped segmentations private.
