#!/usr/bin/env bash
# Compile the actual AFNI cost sources, with libmri supplying supporting routines.
# AFNI_SRC=/path/to/afni AFNI_LIB=/path/to/targets_built bash tests/data/regenerate_registration_cost_refs.sh
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
afni="${AFNI_SRC:-$HOME/Documents/Programming/afni}"
lib="${AFNI_LIB:-$afni/build/targets_built}"
if [ ! -d "$lib" ] && [ -d "$afni/build/macos-arm64/targets_built" ]; then lib="$afni/build/macos-arm64/targets_built"; fi
out="${REGEN_OUT:-$here/conformance/registration_cost.ref}"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
inc=("-I$afni/src")
for d in "$afni"/src/nifti/* "$afni/src/niml" "$afni/src/rickr" "$afni/src/f2c" "$afni/src/f2cdir" "$afni/src/eispack" /opt/homebrew/include /opt/X11/include /usr/local/include; do
    [ ! -d "$d" ] || inc+=("-I$d")
done
# Include mri_genalign.c to access its static GA_setup pointer, without copying
# formulas. Compile thd_correlate.c and mri_genalign_util.c from the same checkout.
# No USE_FENV: deterministic round-to-nearest; no fast-math or fused operations.
cc -O1 -ffp-contract=off "${inc[@]}" "$here/registration_cost_harness.c" \
    "$afni/src/thd_correlate.c" "$afni/src/mri_genalign_util.c" \
    -L"$lib" -lmri -lniftiio -lm -Wl,-rpath,"$lib" -o "$work/harness"
{
    echo '# AFNI GA_scalar_costfun; source compiled with -O1 -ffp-contract=off, no USE_FENV'
    echo "# afni_revision: $(git -C "$afni" rev-parse HEAD)"
    echo "# source_sha256: $(cat "$afni/src/thd_correlate.c" "$afni/src/mri_genalign.c" "$afni/src/mri_genalign_util.c" | shasum -a 256 | cut -d ' ' -f 1)"
    AFNI_LPC_UNWTBLOK=NO AFNI_LPC_OLDWSUM=NO AFNI_LPC_POWER=1 "$work/harness"
    AFNI_LPC_UNWTBLOK=YES AFNI_LPC_OLDWSUM=NO AFNI_LPC_POWER=1 "$work/harness" flags
    AFNI_LPC_UNWTBLOK=NO AFNI_LPC_OLDWSUM=YES AFNI_LPC_POWER=1 "$work/harness" flags
} > "$work/result"
mv "$work/result" "$out"
echo "wrote $out"
