#include "mrilib.h"
#include <stdio.h>
#include <stdlib.h>

int main(int argc, char **argv) {
    if (argc != 3) return 1;
    char *end;
    long row = strtol(argv[2], &end, 10);
    if (end == argv[2] || *end || row < 0 || row >= 42) return 1;
    THD_3dim_dataset *ds = THD_open_dataset(argv[1]);
    if (!ISVALID_DSET(ds)) return 1;
    DSET_load(ds);
    int ok = 0;
    MRI_IMAGE *seed = NULL;
    int nt = DSET_NVALS(ds);
    if (!DSET_LOADED(ds) || DSET_NVOX(ds) != 42 || nt != 40) goto cleanup;
    seed = THD_extract_series(5, ds, 0);
    float y[40];
    if (!seed || THD_extract_array((int)row, ds, 0, y) != 0) goto cleanup;
    float *x = MRI_FLOAT_PTR(seed);
    printf("%d %d\n", DSET_NVOX(ds), nt);
    for (int t = 0; t < nt; t++) printf("%.7f %.7f\n", x[t], y[t]);
    printf("%.8f %.8f\n", THD_pearson_corr(nt, x, y),
           THD_spearman_corr_nd(nt, x, y));
    ok = 1;
cleanup:
    if (seed) mri_free(seed);
    DSET_delete(ds);
    return !ok;
}
